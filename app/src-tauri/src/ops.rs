//! One record per thing the app does on its own: a download, an install, a
//! restart. Each carries its progress and its own log lines, so the window can
//! show what is happening and what happened before.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

const RUNNING: &str = "running";
const INTERRUPTED: &str = "interrupted";
const KEPT: usize = 50;
const MINIMUM_REPORT_GAP: std::time::Duration = std::time::Duration::from_millis(250);

type Notify = dyn Fn(&Op) + Send + Sync;

#[derive(Clone, Deserialize, Serialize)]
pub struct Line {
    pub time: u64,
    pub level: String,
    pub text: String,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Op {
    pub id: u64,
    pub kind: String,
    pub title: String,
    pub state: String,
    pub seen: u64,
    pub total: Option<u64>,
    pub lines: Vec<Line>,
    pub started: u64,
    pub finished: Option<u64>,
    pub message: Option<String>,
}

#[derive(Clone)]
pub struct OpHandle {
    op: Arc<Mutex<Op>>,
    notify: Arc<Notify>,
    last_emit: Arc<Mutex<Instant>>,
}

impl OpHandle {
    pub fn progress(&self, seen: u64, total: Option<u64>) {
        let Ok(mut op) = self.op.lock() else { return };
        op.seen = seen;
        op.total = total;
        let due = self.last_emit.lock().map(|t| t.elapsed() >= MINIMUM_REPORT_GAP).unwrap_or(true);
        if due {
            self.publish(&op);
        }
    }

    pub fn line(&self, level: &str, text: &str) {
        let Ok(mut op) = self.op.lock() else { return };
        op.lines.push(Line { time: now(), level: level.to_string(), text: text.to_string() });
        self.publish(&op);
    }

    /// Record how the operation ended. `message` is the one line a person needs.
    pub fn finish(&self, state: &str, message: &str) {
        let Ok(mut op) = self.op.lock() else { return };
        op.state = state.to_string();
        op.finished = Some(now());
        op.message = Some(message.to_string());
        self.publish(&op);
    }

    pub fn end<T, E: std::fmt::Display>(&self, result: &Result<T, E>) {
        match result {
            Ok(_) => self.finish("done", ""),
            Err(e) => self.finish("failed", &e.to_string()),
        }
    }

    fn publish(&self, op: &Op) {
        if let Ok(mut last) = self.last_emit.lock() {
            *last = Instant::now();
        }
        (self.notify)(op);
    }
}

pub struct Ops {
    next_id: AtomicU64,
    notify: Arc<Notify>,
    /// Operations started by this process, which are live rather than interrupted.
    live: Arc<Mutex<HashSet<u64>>>,
}

impl Ops {
    pub fn new(notify: impl Fn(&Op) + Send + Sync + 'static) -> Self {
        Self { next_id: AtomicU64::new(0), notify: Arc::new(notify), live: Arc::new(Mutex::new(HashSet::new())) }
    }

    /// The newest state of each recorded operation, keeping this process's
    /// running operations live instead of reporting them as interrupted.
    pub fn history(&self, root: &Path) -> Vec<Op> {
        let live: Vec<u64> = self.live.lock().map(|set| set.iter().copied().collect()).unwrap_or_default();
        load_keeping(root, &live)
    }

    /// Open a record and report it at once, so the window shows the work
    /// before the first byte moves.
    pub fn begin(&self, kind: &str, title: &str) -> OpHandle {
        let id = unique_id(&self.next_id);
        if let Ok(mut live) = self.live.lock() {
            live.insert(id);
        }
        let op = Op {
            id,
            kind: kind.to_string(),
            title: title.to_string(),
            state: RUNNING.to_string(),
            seen: 0,
            total: None,
            lines: Vec::new(),
            started: now(),
            finished: None,
            message: None,
        };
        let handle = OpHandle {
            op: Arc::new(Mutex::new(op)),
            notify: Arc::clone(&self.notify),
            last_emit: Arc::new(Mutex::new(Instant::now())),
        };
        let snapshot: Option<Op> = handle.op.lock().ok().map(|op| op.clone());
        if let Some(op) = snapshot {
            handle.publish(&op);
        }
        handle
    }
}

pub fn log_path(root: &Path) -> PathBuf {
    root.join("operations.jsonl")
}

/// Unique across launches, so a new session never reuses the number of an
/// operation recorded by an earlier one.
fn unique_id(counter: &AtomicU64) -> u64 {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
    nanos + counter.fetch_add(1, Ordering::SeqCst)
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

static LOG_LOCK: Mutex<()> = Mutex::new(());

/// Take an exclusive advisory lock on the log file, retrying briefly. The
/// kernel releases it if the process exits, so no lock file can go stale or
/// be deleted while another process owns it.
fn lock_log(file: &std::fs::File) -> bool {
    let started = std::time::Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return true,
            Err(std::fs::TryLockError::WouldBlock) => {}
            Err(std::fs::TryLockError::Error(_)) => return false,
        }
        if started.elapsed() > std::time::Duration::from_secs(2) {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Append one line per change, so a quit halfway through loses nothing. Each
/// record is written in one call under a lock, so two operations cannot join
/// their lines together and two app windows cannot race a compaction.
pub fn record(root: &Path, op: &Op) {
    let Ok(line) = serde_json::to_string(op) else { return };
    let _ = std::fs::create_dir_all(root);
    let _guard = LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut file) = std::fs::OpenOptions::new().create(true).read(true).append(true).open(log_path(root)) else { return };
    if !lock_log(&file) {
        return;
    }
    use std::io::Write as _;
    let _ = file.write_all(format!("{line}\n").as_bytes());
    let _ = file.unlock();
}

/// The newest state of each recorded operation, oldest first. An operation
/// that was still running when the app last quit never finished, so it is
/// shown as interrupted rather than as still working.
pub fn load(root: &Path) -> Vec<Op> {
    load_keeping(root, &[])
}

fn load_keeping(root: &Path, live: &[u64]) -> Vec<Op> {
    let Ok(raw) = std::fs::read_to_string(log_path(root)) else { return Vec::new() };
    parse_ops(&raw, live)
}

fn parse_ops(raw: &str, live: &[u64]) -> Vec<Op> {
    let mut ops: Vec<Op> = Vec::new();
    let mut seen: Vec<u64> = Vec::new();
    for line in raw.lines().rev() {
        let Ok(value) = serde_json::from_str::<Value>(line) else { continue };
        let Ok(op) = serde_json::from_value::<Op>(value) else { continue };
        if seen.contains(&op.id) {
            continue;
        }
        seen.push(op.id);
        ops.push(match op.state.as_str() {
            RUNNING if !live.contains(&op.id) => {
                Op { state: INTERRUPTED.to_string(), message: Some("the app quit before this finished".to_string()), ..op }
            }
            _ => op,
        });
    }
    ops.reverse();
    let stale = ops.len().saturating_sub(KEPT);
    ops.split_off(stale)
}

/// Rewrite the log with only the newest state of each kept operation, so the
/// file does not grow forever with repeated progress records.
pub fn prune(root: &Path) {
    use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
    let _guard = LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _ = std::fs::create_dir_all(root);
    let Ok(mut file) = std::fs::OpenOptions::new().create(true).read(true).write(true).open(log_path(root)) else { return };
    if !lock_log(&file) {
        return;
    }
    let mut raw = String::new();
    if file.read_to_string(&mut raw).is_err() {
        let _ = file.unlock();
        return;
    }
    let ops = parse_ops(&raw, &[]);
    if ops.is_empty() {
        let _ = file.unlock();
        return;
    }
    let data: String = ops.iter().filter_map(|op| serde_json::to_string(op).ok()).map(|line| format!("{line}\n")).collect();
    // Rewrite the same file in place while holding its lock, so a concurrent
    // append cannot replace or be replaced by an older snapshot.
    let _ = file.set_len(0);
    let _ = file.seek(SeekFrom::Start(0));
    let _ = file.write_all(data.as_bytes());
    let _ = file.flush();
    let _ = file.unlock();
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use serde_json::json;

    use super::{load, prune, record, Ops};

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("bcm-ops-{name}"));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn ops_in(scratch: &Scratch) -> Ops {
        let root = scratch.0.clone();
        Ops::new(move |op| record(&root, op))
    }

    #[test]
    fn a_finished_operation_is_read_back_with_its_log_lines() {
        let scratch = Scratch::new("finished");
        let op = ops_in(&scratch).begin("download", "Qwen3.5 4B");
        op.progress(10, Some(20));
        op.line("info", "halfway");
        op.finish("done", "installed");
        let loaded = load(&scratch.0);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].state, "done");
        assert_eq!(loaded[0].message.as_deref(), Some("installed"));
        assert_eq!(loaded[0].lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["halfway"]);
        assert_eq!(loaded[0].seen, 10);
        assert_eq!(loaded[0].total, Some(20));
    }

    #[test]
    fn the_last_state_of_an_operation_wins_over_earlier_ones() {
        let scratch = Scratch::new("last-state");
        let op = ops_in(&scratch).begin("install", "llama.cpp b13581");
        op.progress(5, Some(10));
        op.progress(10, Some(10));
        op.finish("failed", "unpacking exited with 2");
        let loaded = load(&scratch.0);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].seen, 10);
        assert_eq!(loaded[0].state, "failed");
        assert_eq!(loaded[0].message.as_deref(), Some("unpacking exited with 2"));
    }

    #[test]
    fn an_operation_still_running_at_quit_is_interrupted() {
        let scratch = Scratch::new("interrupted");
        ops_in(&scratch).begin("download", "Gemma 4 E2B").progress(3, Some(9));
        let loaded = load(&scratch.0);
        assert_eq!(loaded[0].state, "interrupted");
        assert_eq!(loaded[0].title, "Gemma 4 E2B");
        assert_eq!(loaded[0].message.as_deref(), Some("the app quit before this finished"));
    }

    #[test]
    fn operations_keep_their_order_and_an_empty_log_loads_nothing() {
        let scratch = Scratch::new("order");
        assert!(load(&scratch.0).is_empty());
        let ops = ops_in(&scratch);
        ops.begin("model", "Load Qwen3.5 4B").finish("done", "");
        ops.begin("model", "Load Gemma 4 E2B").finish("done", "");
        let titles: Vec<String> = load(&scratch.0).into_iter().map(|o| o.title).collect();
        assert_eq!(titles, ["Load Qwen3.5 4B".to_string(), "Load Gemma 4 E2B".to_string()]);
    }

    #[test]
    fn a_line_that_is_not_an_operation_is_skipped() {
        let scratch = Scratch::new("bad-line");
        std::fs::write(
            super::log_path(&scratch.0),
            format!(
                "{}\n{}\n",
                json!({"x": 1}),
                json!({"id": 7, "kind": "x", "title": "t", "state": "done", "seen": 0, "total": null, "lines": [], "started": 1, "finished": 2, "message": ""})
            ),
        )
        .unwrap();
        let loaded = load(&scratch.0);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].title, "t");
    }

    #[test]
    fn operations_from_an_earlier_session_are_kept_separate_from_new_ones() {
        let scratch = Scratch::new("two-sessions");
        ops_in(&scratch).begin("download", "From the first session").finish("done", "");
        ops_in(&scratch).begin("download", "From the second session").finish("done", "");
        let loaded = load(&scratch.0);
        let titles: Vec<String> = loaded.iter().map(|o| o.title.clone()).collect();
        assert_eq!(titles, ["From the first session".to_string(), "From the second session".to_string()]);
    }

    #[test]
    fn an_operation_started_by_this_process_stays_running_in_the_history() {
        let scratch = Scratch::new("live-history");
        let ops = ops_in(&scratch);
        let started = ops.begin("download", "Qwen3.5 4B");
        assert_eq!(started.op.lock().unwrap().title, "Qwen3.5 4B");
        let live = ops.history(&scratch.0);
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].state, "running");
        // A fresh process sees the same record as interrupted.
        assert_eq!(load(&scratch.0)[0].state, "interrupted");
    }

    #[test]
    fn pruning_keeps_the_newest_state_of_each_operation() {
        let scratch = Scratch::new("prune");
        let ops = ops_in(&scratch);
        let op = ops.begin("download", "Qwen3.5 4B");
        op.progress(1, Some(10));
        op.line("info", "one");
        op.line("info", "two");
        op.finish("done", "ready");
        let lines_before = std::fs::read_to_string(super::log_path(&scratch.0)).unwrap().lines().count();
        assert!(lines_before > 1, "the log should start with several records");
        prune(&scratch.0);
        let lines_after = std::fs::read_to_string(super::log_path(&scratch.0)).unwrap().lines().count();
        assert_eq!(lines_after, 1);
        let loaded = load(&scratch.0);
        assert_eq!(loaded[0].state, "done");
        assert_eq!(loaded[0].message.as_deref(), Some("ready"));
    }

    #[test]
    fn only_the_newest_fifty_operations_are_kept() {
        let scratch = Scratch::new("keep-fifty");
        let ops = ops_in(&scratch);
        for n in 0..55 {
            ops.begin("model", &format!("Load model {n}")).finish("done", "");
        }
        let loaded = load(&scratch.0);
        assert_eq!(loaded.len(), 50);
        assert_eq!(loaded.first().unwrap().title, "Load model 5");
        assert_eq!(loaded.last().unwrap().title, "Load model 54");
    }
}

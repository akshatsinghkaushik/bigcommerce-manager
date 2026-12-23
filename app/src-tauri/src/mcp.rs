//! MCP client for the manager binary.
//!
//! The app does not reimplement driving the control panel: it starts the same
//! `bigcommerce-manager` binary the CLI and every other harness use, and speaks
//! MCP to it over stdio. One code path for the browser, the refs and the audit
//! trail, whichever front end is asking.

use std::io::{BufRead, BufReader, Write};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// How long a call may wait for the manager before it is treated as stalled.
const RPC_TIMEOUT: Duration = Duration::from_secs(60);
/// A restart waits for the old manager to stop its session, which finishes
/// the video and writes report.md and report.html before exiting.
const STOP_TIMEOUT: Duration = Duration::from_secs(120);
const START_TIMEOUT: Duration = Duration::from_secs(30);

pub struct Mcp {
    child: std::process::Child,
    stdin: std::process::ChildStdin,
    lines: mpsc::Receiver<std::io::Result<String>>,
    next_id: i64,
    broken: bool,
    pending_stop: bool,
}

pub fn data_dir() -> std::path::PathBuf {
    dirs::data_dir().unwrap_or_default().join("bigcommerce-manager")
}

pub fn manager_file_name() -> &'static str {
    if cfg!(windows) { "bigcommerce-manager.exe" } else { "bigcommerce-manager" }
}

/// The manager that shipped inside the app bundle, wherever the platform put it.
pub fn bundled_manager() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let file = manager_file_name();
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    for folder in [dir.to_path_buf(), dir.join(".."), dir.join("../Resources"), dir.join("resources")] {
        candidates.push(folder.join(file));
        candidates.push(folder.join("bin").join("manager-bin"));
    }
    candidates.into_iter().find(|path| path.is_file())
}

/// Keep the copy in the data directory the same build as the one in the app
/// bundle, so the app and the manager it starts never drift apart.
pub fn refresh_copy() {
    let Some(bundled) = bundled_manager() else { return };
    let target = data_dir().join(manager_file_name());
    let identical = |a: &std::path::Path, b: &std::path::Path| {
        match (std::fs::read(a), std::fs::read(b)) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        }
    };
    if identical(&bundled, &target) {
        return;
    }
    if std::fs::create_dir_all(data_dir()).is_err() {
        return;
    }
    let _ = std::fs::copy(&bundled, &target);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(&target) {
            let mut perms = meta.permissions();
            perms.set_mode(0o755);
            let _ = std::fs::set_permissions(&target, perms);
        }
    }
}

/// Where the app runs the manager from: its own copy, then the bundle, then `PATH`.
pub fn manager_binary() -> std::path::PathBuf {
    let copy = data_dir().join(manager_file_name());
    if copy.is_file() {
        return copy;
    }
    bundled_manager().unwrap_or_else(|| std::path::PathBuf::from(manager_file_name()))
}

impl Mcp {
    pub fn start(binary: &std::path::Path) -> std::io::Result<Self> {
        let mut child = std::process::Command::new(binary)
            .env("PATH", super::deps::search_path())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()?;
        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = BufReader::new(child.stdout.take().expect("piped stdout"));
        let (sender, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in stdout.lines() {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let mut mcp = Self { child, stdin, lines, next_id: 1, broken: false, pending_stop: false };
        let initialize = mcp.rpc_bounded(
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "bigcommerce-manager-app", "version": "0.1.0" }
            }),
            START_TIMEOUT,
        );
        if let Err(error) = initialize {
            mcp.shutdown();
            return Err(error);
        }
        if let Err(error) = mcp.notify("notifications/initialized", json!({})) {
            mcp.shutdown();
            return Err(error);
        }
        Ok(mcp)
    }

    fn send(&mut self, obj: Value) -> std::io::Result<()> {
        let result = writeln!(self.stdin, "{obj}").and_then(|()| self.stdin.flush());
        if result.is_err() {
            self.broken = true;
        }
        result
    }

    fn notify(&mut self, method: &str, params: Value) -> std::io::Result<()> {
        self.send(json!({ "jsonrpc": "2.0", "method": method, "params": params }))
    }

    pub fn rpc(&mut self, method: &str, params: Value) -> std::io::Result<Value> {
        self.rpc_bounded(method, params, RPC_TIMEOUT)
    }

    fn rpc_bounded(&mut self, method: &str, params: Value, timeout: Duration) -> std::io::Result<Value> {
        if self.broken {
            return Err(std::io::Error::other("the manager connection is closed"));
        }
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                self.broken = true;
                return Err(std::io::Error::other("the manager did not answer within the time limit"));
            }
            let line = match self.lines.recv_timeout(remaining) {
                Ok(Ok(line)) => line,
                Ok(Err(error)) => {
                    self.broken = true;
                    return Err(error);
                }
                Err(RecvTimeoutError::Timeout) => {
                    self.broken = true;
                    return Err(std::io::Error::other("the manager did not answer within the time limit"));
                }
                Err(RecvTimeoutError::Disconnected) => {
                    self.broken = true;
                    return Err(std::io::Error::other("the manager exited"));
                }
            };
            let Ok(value) = serde_json::from_str::<Value>(line.trim()) else { continue };
            if value.get("id").and_then(Value::as_i64) != Some(id) {
                continue;
            }
            if let Some(error) = value.get("error") {
                return Err(std::io::Error::other(error.to_string()));
            }
            return Ok(value.get("result").cloned().unwrap_or(Value::Null));
        }
    }

    /// Whether the process has exited, regardless of a timed-out stop.
    pub fn exited(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    /// Whether the process has exited or the connection has failed. While a
    /// stop is still pending on a live process, it is not dead: killing it
    /// now could lose the report and video it is finalizing.
    pub fn is_dead(&mut self) -> bool {
        self.exited() || (self.broken && !self.pending_stop)
    }

    /// End the process and reap it, so repeated restarts do not leave zombies.
    pub fn shutdown(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    /// Call one tool and return its text, or its error text. Tool errors are
    /// content, not transport failures, so they come back as an Err string the
    /// agent can read.
    pub fn call(&mut self, name: &str, args: Value) -> Result<String, String> {
        // bc_wait can wait up to a minute for the page, then needs time to
        // return and audit the result.
        let timeout = if name == "bc_wait" { Duration::from_secs(90) } else { RPC_TIMEOUT };
        let result = self
            .rpc_bounded("tools/call", json!({ "name": name, "arguments": args }), timeout)
            .map_err(|e| e.to_string())?;
        let text = result
            .get("content")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(|c| c.get("text"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if result.get("isError").and_then(Value::as_bool).unwrap_or(false) {
            Err(text)
        } else {
            Ok(text)
        }
    }

    pub fn tools(&mut self) -> Result<Vec<Value>, String> {
        let result = self.rpc("tools/list", json!({})).map_err(|e| e.to_string())?;
        Ok(result.get("tools").and_then(Value::as_array).cloned().unwrap_or_default())
    }
}

/// The single manager process the app owns, with how it was started so a dead
/// one can be replaced without the caller caring.
pub struct Manager {
    pub binary: std::path::PathBuf,
    pub client: Mutex<Option<Mcp>>,
}

impl Manager {
    pub fn new(binary: std::path::PathBuf) -> Self {
        Self { binary, client: Mutex::new(None) }
    }

    pub fn with<R>(&self, f: impl FnOnce(&mut Mcp) -> R) -> Result<R, String> {
        let mut guard = self.client.lock().map_err(|e| e.to_string())?;
        if guard.as_ref().is_some_and(|mcp| mcp.pending_stop) {
            let exited = guard.as_mut().is_some_and(|mcp| mcp.exited());
            if !exited {
                return Err("the manager is still finishing the previous run; wait for it to finish before starting another".to_string());
            }
        }
        if guard.as_mut().is_some_and(|mcp| mcp.is_dead()) {
            if let Some(mut dead) = guard.take() {
                dead.shutdown();
            }
        }
        if guard.is_none() {
            let mcp = Mcp::start(&self.binary).map_err(|e| e.to_string())?;
            *guard = Some(mcp);
        }
        let mcp = guard.as_mut().expect("just started");
        let result = f(mcp);
        let dead = mcp.is_dead();
        if dead {
            if let Some(mut dead) = guard.take() {
                dead.shutdown();
            }
        }
        Ok(result)
    }

    /// Replace the process, for a restart button or after a crash.
    pub fn restart(&self) -> Result<(), String> {
        let mut guard = self.client.lock().map_err(|e| e.to_string())?;
        if let Some(mcp) = guard.as_mut() {
            if mcp.pending_stop {
                // A stop is already finishing in the old manager; wait for it
                // to exit rather than kill it or send another request.
                if !mcp.exited() {
                    return Err("the old manager is still finishing its run; wait for it to finish before starting another".to_string());
                }
            } else if mcp.exited() {
                // An exited process needs no graceful stop.
            } else if let Err(error) = mcp.rpc_bounded(
                "tools/call",
                json!({ "name": "bc_session", "arguments": { "action": "stop" } }),
                STOP_TIMEOUT,
            ) {
                if !mcp.exited() {
                    mcp.pending_stop = true;
                    return Err(format!(
                        "the old manager did not finish its run ({error}); it is still running so the report and video are not lost"
                    ));
                }
            }
        }
        if let Some(mut mcp) = guard.take() {
            mcp.shutdown();
        }
        let mcp = Mcp::start(&self.binary).map_err(|e| e.to_string())?;
        *guard = Some(mcp);
        Ok(())
    }
}

//! Audit trail and screen recording for one agent run.
//!
//! Every tool call is appended to `audit.jsonl` (what was asked, against which
//! page, what came back). Calls that could have changed something also keep a
//! screenshot of the result. The browser streams screencast frames into
//! `frames/` while the run is live, and `stop` turns those frames into an mp4
//! with their real timings plus a report that reads as a step by step account.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::config;
use crate::error::{AppError, Result};

pub struct Event {
    pub tool: String,
    pub args: Value,
    pub ok: bool,
    pub ms: u64,
    pub label: String,
    pub section: String,
    pub url: String,
    pub summary: Option<String>,
    pub error: Option<String>,
    pub network: Vec<Value>,
    pub undo: Option<Value>,
    pub reverts: Option<u64>,
}

pub struct Session {
    pub dir: PathBuf,
    seq: u64,
    steps: usize,
    started: String,
    keep_frames: bool,
    reserved: Option<u64>,
}

impl Session {
    pub fn create(label: &str) -> Result<Self> {
        let started = iso_now();
        let dir = config::sessions_root().join(format!("{}-{}", stamp_dir(), slugify(label)));
        fs::create_dir_all(dir.join("frames"))?;
        fs::create_dir_all(dir.join("steps"))?;
        fs::write(
            dir.join("session.json"),
            serde_json::to_string_pretty(&json!({ "startedAt": started, "label": label })).unwrap_or_default(),
        )?;
        Ok(Self {
            dir,
            seq: 0,
            steps: 0,
            started,
            keep_frames: config::load().map(|c| c.keep_frames).unwrap_or(false),
            reserved: None,
        })
    }

    /// Join a run another process created, so a CLI call lands in the same
    /// audit trail and video as the session it belongs to.
    pub fn attach(dir: PathBuf) -> Result<Self> {
        let started = fs::read_to_string(dir.join("session.json"))
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .and_then(|v| v.get("startedAt").and_then(Value::as_str).map(str::to_string))
            .unwrap_or_else(iso_now);
        fs::create_dir_all(dir.join("frames"))?;
        fs::create_dir_all(dir.join("steps"))?;
        let seq = count_lines(&dir.join("audit.jsonl"));
        let steps = count_files(&dir.join("steps"));
        Ok(Self {
            dir,
            seq,
            steps,
            started,
            keep_frames: config::load().map(|c| c.keep_frames).unwrap_or(false),
            reserved: None,
        })
    }

    /// Reserve the next action number in the shared audit file, before a
    /// screenshot name or audit line is built from it. Two processes sharing
    /// one run therefore never write the same number.
    pub fn next_seq(&mut self) -> Result<u64> {
        if let Some(n) = self.reserved {
            return Ok(n);
        }
        let dir = self.dir.clone();
        let lock = RunLock::acquire(&dir)?;
        let mut n = self.seq.max(max_audit_seq(&dir)).max(max_reserved(&dir)) + 1;
        loop {
            let marker = dir.join(format!(".seq-{n}"));
            match OpenOptions::new().write(true).create_new(true).open(&marker) {
                Ok(_) => break,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
                Err(e) => {
                    return Err(AppError::new("session_io", format!("could not reserve an action number in {}: {e}", dir.display())));
                }
            }
        }
        drop(lock);
        self.seq = n;
        self.reserved = Some(n);
        Ok(n)
    }

    pub fn info(&self) -> Value {
        json!({
            "dir": self.dir.to_string_lossy(),
            "events": self.seq,
            "steps": self.steps,
            "frames": count_files(&self.dir.join("frames")),
            "startedAt": self.started,
        })
    }

    /// Append one tool call, with the screenshot already taken by the caller.
    /// The sequence number is taken from the shared audit file under a lock,
    /// so processes that share a run cannot write the same number.
    pub fn event(&mut self, ev: Event, shot: Option<String>) -> Result<()> {
        let dir = self.dir.clone();
        let lock = RunLock::acquire(&dir)?;
        let seq = match self.reserved.take() {
            Some(n) => n,
            None => self.seq.max(max_audit_seq(&dir)).max(max_reserved(&dir)) + 1,
        };
        self.seq = seq;
        if shot.is_some() {
            self.steps += 1;
        }
        let line = json!({
            "seq": seq,
            "at": iso_now(),
            "ms": ev.ms,
            "tool": ev.tool,
            "label": ev.label,
            "args": ev.args,
            "ok": ev.ok,
            "section": ev.section,
            "url": ev.url,
            "summary": ev.summary,
            "screenshot": shot,
            "error": ev.error,
            "network": ev.network,
            "undo": ev.undo,
            "reverts": ev.reverts,
        });
        let result = append_line(&dir.join("audit.jsonl"), &line.to_string());
        let _ = fs::remove_file(dir.join(format!(".seq-{seq}")));
        drop(lock);
        result
    }

    /// Save the refs and the page fingerprint they were scanned from in one
    /// atomic file, so another process cannot mix one scan's refs with another
    /// scan's fingerprint.
    pub fn save_ref_state(&self, refs: &[Value], sig: Option<&str>) -> Result<()> {
        let path = self.dir.join("refs.json");
        let tmp = self.dir.join(format!("refs.json.{}.tmp", std::process::id()));
        let body = json!({ "sig": sig.filter(|s| !s.is_empty()), "refs": refs });
        fs::write(&tmp, body.to_string())?;
        fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn load_ref_state(&self) -> (Vec<Value>, Option<String>) {
        let Ok(raw) = fs::read_to_string(self.dir.join("refs.json")) else { return (Vec::new(), None) };
        let Ok(value) = serde_json::from_str::<Value>(&raw) else { return (Vec::new(), None) };
        if let Some(array) = value.as_array() {
            return (array.clone(), None);
        }
        let refs = value.get("refs").and_then(Value::as_array).cloned().unwrap_or_default();
        let sig = value.get("sig").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string);
        (refs, sig)
    }

    pub fn load_refs(&self) -> Vec<Value> {
        self.load_ref_state().0
    }

    /// Register a frame the caller already wrote, so it lands in the video.
    pub fn add_frame(&self, relative: &str) {
        let line = json!({ "file": relative, "ts": now_ms() });
        let _ = append_line(&self.dir.join("frames.jsonl"), &line.to_string());
    }

    /// Every recorded action of the run, oldest first.
    pub fn lines(&self) -> Vec<Value> {
        let Ok(raw) = fs::read_to_string(self.dir.join("audit.jsonl")) else {
            return Vec::new();
        };
        raw.lines()
            .filter(|l| !l.trim().is_empty())
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect()
    }

    pub fn tail(&self, limit: usize) -> Vec<Value> {
        let all = self.lines();
        let skip = all.len().saturating_sub(limit);
        all[skip..].to_vec()
    }

    /// The action with a number, or the error that names what was found.
    pub fn action(&self, seq: u64) -> std::result::Result<Value, String> {
        let line = self
            .lines()
            .into_iter()
            .find(|l| l.get("seq").and_then(Value::as_u64) == Some(seq))
            .ok_or_else(|| format!("action {seq} is not in this run"))?;
        let tool = line.get("tool").and_then(Value::as_str).unwrap_or("action").to_string();
        if line.get("ok").and_then(Value::as_bool) != Some(true) {
            return Err(format!("action {seq} ({tool}) failed, so there is nothing to put back"));
        }
        Ok(line)
    }

    /// Follow an action's reverts to the newest one. The number is the action
    /// to act on next, and the flag says whether the first action is currently
    /// undone: each revert flips that, so a reverted revert leaves it applied.
    pub fn chain_head(&self, seq: u64) -> (u64, bool) {
        let mut head = seq;
        let mut undone = false;
        let lines = self.lines();
        loop {
            let next = lines
                .iter()
                .filter(|l| {
                    l.get("tool").and_then(Value::as_str) == Some("revert")
                        && l.get("reverts").and_then(Value::as_u64) == Some(head)
                        && l.get("ok").and_then(Value::as_bool) == Some(true)
                })
                .filter_map(|l| l.get("seq").and_then(Value::as_u64))
                .max();
            match next {
                Some(revert) if revert > head => {
                    head = revert;
                    undone = !undone;
                }
                _ => return (head, undone),
            }
        }
    }

    /// Frames -> mp4, each frame held until the next one was taken.
    fn build_video(&self, ffmpeg: &Path) -> Option<PathBuf> {
        let raw = fs::read_to_string(self.dir.join("frames.jsonl")).ok()?;
        let mut present: Vec<(String, u64)> = Vec::new();
        for line in raw.lines().filter(|l| !l.trim().is_empty()) {
            let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
            let (Some(file), Some(ts)) = (v.get("file").and_then(Value::as_str), v.get("ts").and_then(Value::as_u64))
            else {
                continue;
            };
            if self.dir.join(file).exists() {
                present.push((file.to_string(), ts));
            }
        }
        if present.is_empty() {
            return None;
        }
        present.sort_by_key(|(_, ts)| *ts);
        if present.len() == 1 {
            let first = present[0].clone();
            present.push((first.0, first.1 + 1000));
        }
        let mut list = String::new();
        for (i, (file, ts)) in present.iter().enumerate() {
            let dur = match present.get(i + 1) {
                Some((_, next)) => ((next.saturating_sub(*ts)) as f64 / 1000.0).clamp(0.1, 30.0),
                None => 0.8,
            };
            list.push_str(&format!("file '{file}'\nduration {dur:.3}\n"));
        }
        let list_path = self.dir.join("frames.txt");
        fs::write(&list_path, list).ok()?;
        let out = self.dir.join("video.mp4");
        let status = std::process::Command::new(ffmpeg)
            .args([
                "-y",
                "-f",
                "concat",
                "-safe",
                "0",
                "-i",
                &list_path.to_string_lossy(),
                // ffmpeg 9 dropped -vsync in favour of -fps_mode.
                "-fps_mode",
                "vfr",
                "-vf",
                "scale=trunc(iw/2)*2:trunc(ih/2)*2",
                "-pix_fmt",
                "yuv420p",
                "-movflags",
                "+faststart",
                &out.to_string_lossy(),
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .ok()?;
        if !status.success() {
            return None;
        }
        if !self.keep_frames {
            let _ = fs::remove_dir_all(self.dir.join("frames"));
        }
        Some(out)
    }

    /// The human report: a timeline a person can read in one pass, and the
    /// first thing that loads when the run ends.
    fn build_report(&self, store: &str, video: bool) -> Result<PathBuf> {
        let lines = self.tail(1000);
        let failed = lines.iter().filter(|l| l.get("ok").and_then(Value::as_bool) == Some(false)).count();
        let changed = lines
            .iter()
            .filter(|l| l.get("screenshot").and_then(Value::as_str).is_some())
            .count();
        let mut rows = String::new();
        for l in &lines {
            let ok = l.get("ok").and_then(Value::as_bool).unwrap_or(true);
            let at = l.get("at").and_then(Value::as_str).unwrap_or("");
            let shot = l.get("screenshot").and_then(Value::as_str);
            let summary = l
                .get("summary")
                .and_then(Value::as_str)
                .or_else(|| l.get("error").and_then(Value::as_str))
                .unwrap_or("");
            rows.push_str(&format!(
                r#"<tr{C}><td class="n">{seq}</td><td class="t">{time}</td><td class="a">{tool}</td><td class="p">{section}</td><td class="s">{summary}{shot}</td></tr>
"#,
                C = if ok { "" } else { r#" class="bad""# },
                seq = l.get("seq").and_then(Value::as_u64).unwrap_or(0),
                time = esc(&time_of(at)),
                tool = esc(l.get("tool").and_then(Value::as_str).unwrap_or("")),
                section = esc(l.get("section").and_then(Value::as_str).unwrap_or("")),
                summary = if ok {
                    esc(summary)
                } else {
                    format!("<span class=\"tag\">failed</span> {}", esc(summary))
                },
                shot = shot
                    .map(|s| format!(r#" <a class="shot" href="{}">shot</a>"#, esc(s)))
                    .unwrap_or_default(),
            ));
        }
        let mut net_rows = String::new();
        let mut calls = 0;
        for l in &lines {
            let seq = l.get("seq").and_then(Value::as_u64).unwrap_or(0);
            let action = l.get("summary").and_then(Value::as_str).unwrap_or("");
            for c in l.get("network").and_then(Value::as_array).cloned().unwrap_or_default() {
                calls += 1;
                net_rows.push_str(&format!(
                    r#"<tr><td class="n">{seq}</td><td>{action}</td><td class="a">{method}</td><td class="p">{path}</td><td class="n">{status}</td><td class="n">{ms}ms</td></tr>
"#,
                    seq = seq,
                    action = esc(action),
                    method = esc(c.get("method").and_then(Value::as_str).unwrap_or("")),
                    path = esc(c.get("path").and_then(Value::as_str).unwrap_or("")),
                    status = c.get("status").and_then(Value::as_u64).unwrap_or(0),
                    ms = c.get("ms").and_then(Value::as_u64).unwrap_or(0),
                ));
            }
        }
        let network_block = if calls == 0 {
            r#"<section><h2>Network</h2><p class="muted">No calls recorded for this run.</p></section>"#.to_string()
        } else {
            format!(
                r#"<section><h2>Network</h2><p class="muted">{calls} calls, assets and telemetry excluded.</p>
<table><thead><tr><th>#</th><th>Action</th><th>Method</th><th>Path</th><th>Status</th><th>Time</th></tr></thead>
<tbody>
{net_rows}</tbody></table></section>"#
            )
        };
        let video_block = if video {
            r#"<video src="video.mp4" controls preload="metadata"></video>"#.to_string()
        } else {
            r#"<p class="muted">No recording for this run.</p>"#.to_string()
        };
        let html = format!(
            r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Run {run}</title>
<style>
:root{{color-scheme:dark;--bg:#121118;--card:#191822;--fg:#edeff3;--mut:#b1b8c5;--line:#2b2a37;--accent:#7ea6ff;--bad:#ff8a80;--ok:#3fe0cc;--radius:10px}}
.logo{{width:40px;height:40px;flex:none}}
.brand{{display:flex;gap:.75rem;align-items:center}}
*{{box-sizing:border-box}}
body{{margin:0;background:var(--bg);color:var(--fg);font:15px/1.55 ui-sans-serif,system-ui,-apple-system,"Segoe UI",sans-serif;-webkit-font-smoothing:antialiased}}
main{{max-width:64rem;margin:0 auto;padding:2.5rem 1.25rem 4rem}}
header{{display:flex;flex-wrap:wrap;gap:1.5rem;justify-content:space-between;align-items:flex-end;border-bottom:1px solid var(--line);padding-bottom:1.25rem}}
h1{{font-size:1.05rem;margin:0 0 .2rem;font-weight:600;letter-spacing:-.01em}}
p.sub{{margin:0;color:var(--mut);font-size:.85rem}}
.stats{{display:flex;gap:1.75rem;margin:0;padding:0;list-style:none}}
.stats b{{display:block;font-size:1.5rem;font-weight:600;font-variant-numeric:tabular-nums;line-height:1.2}}
.stats span{{font-size:.8rem;color:var(--mut)}}
section{{margin-top:2rem}}
h2{{font-size:.95rem;font-weight:600;margin:0 0 .6rem}}
table{{width:100%;border-collapse:collapse;font-size:.83rem;font-variant-numeric:tabular-nums}}
thead th{{text-align:left;font-weight:600;color:var(--mut);font-size:.8rem;padding:.5rem .6rem;border-bottom:1px solid var(--line)}}
td{{padding:.55rem .6rem;border-bottom:1px solid var(--line);vertical-align:top}}
td.n,td.t{{color:var(--mut);white-space:nowrap}}
td.a{{font-weight:600;white-space:nowrap}}
td.p{{color:var(--mut);white-space:nowrap}}
tr.bad td{{color:var(--bad)}}
.tag{{font-weight:600;margin-right:.25rem}}
a{{color:var(--accent);text-decoration-thickness:1px;text-underline-offset:2px}}
a:focus-visible,video:focus-visible{{outline:2px solid var(--accent);outline-offset:2px}}
a.shot{{font-size:.78rem;white-space:nowrap}}
video{{width:100%;border-radius:var(--radius);border:1px solid var(--line);background:#000}}
p.muted{{color:var(--mut);font-size:.85rem}}
@media (max-width:40rem){{td.p{{display:none}}}}
</style></head>
<body><main>
<header>
  <div class="brand">
    {logo}
    <div>
      <h1>Control panel run</h1>
      <p class="sub">{store} - started {started}</p>
    </div>
  </div>
  <ul class="stats">
    <li><b>{steps}</b><span>steps</span></li>
    <li><b>{changed}</b><span>changes</span></li>
    <li><b>{failed}</b><span>failed</span></li>
  </ul>
</header>
<section><h2>Recording</h2>{video_block}</section>
<section><h2>Timeline</h2>
<table><thead><tr><th>#</th><th>Time (UTC)</th><th>Action</th><th>Page</th><th>Result</th></tr></thead>
<tbody>
{rows}</tbody></table>
</section>
{network_block}
</main></body></html>
"#,
            run = esc(&self.dir.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()),
            logo = include_str!("../app/public/logo.svg").replacen("<svg ", "<svg class=\"logo\" aria-hidden=\"true\" ", 1),
            store = esc(store),
            started = esc(&self.started),
            steps = lines.len(),
            changed = changed,
            failed = failed,
            video_block = video_block,
            rows = rows,
            network_block = network_block,
        );
        let file = self.dir.join("report.html");
        fs::write(&file, html)?;
        Ok(file)
    }

    pub fn stop(&self, store: &str) -> Result<Value> {
        let ffmpeg = ffmpeg_path();
        let video = ffmpeg.as_deref().and_then(|path| self.build_video(path));
        let markdown = self.dir.join("report.md");
        fs::write(&markdown, self.markdown(store, video.is_some()))?;
        let report = self.build_report(store, video.is_some())?;
        Ok(json!({
            "dir": self.dir.to_string_lossy(),
            "video": video.as_ref().map(|v| v.to_string_lossy().to_string()),
            "videoCommand": if video.is_none() { Some(ffmpeg_install_hint()) } else { None },
            "report": report.to_string_lossy(),
            "markdown": markdown.to_string_lossy(),
            "events": self.seq,
            "steps": self.steps,
        }))
    }

    /// The same run as a compact markdown document: a header an agent can scan,
    /// a step table, the failures, and the whole record as fenced JSON.
    fn markdown(&self, store: &str, video: bool) -> String {
        let lines = self.tail(1000);
        let failures: Vec<&Value> = lines
            .iter()
            .filter(|l| l.get("ok").and_then(Value::as_bool) == Some(false))
            .collect();
        let with_shot = lines.iter().filter(|l| l.get("screenshot").and_then(Value::as_str).is_some()).count();
        let mut out = String::new();
        out.push_str(&format!("# Run {}\n\n", self.dir.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()));
        out.push_str(&format!("- store: {store}\n"));
        out.push_str(&format!("- started: {}\n", self.started));
        out.push_str(&format!("- ended: {}\n", iso_now()));
        out.push_str(&format!(
            "- outcome: {} steps, {} with a screenshot, {} failed\n",
            lines.len(),
            with_shot,
            failures.len()
        ));
        out.push_str(&format!("- video: {}\n\n", if video { "video.mp4" } else { "none" }));
        out.push_str("## Steps\n\n| # | at | action | page | summary |\n|---|---|---|---|---|\n");
        for l in &lines {
            let row = |k: &str| l.get(k).and_then(Value::as_str).unwrap_or("");
            let summary = l
                .get("summary")
                .and_then(Value::as_str)
                .or_else(|| l.get("error").and_then(Value::as_str))
                .unwrap_or("");
            out.push_str(&format!(
                "| {} | {} | {} | {} | {} |\n",
                l.get("seq").and_then(Value::as_u64).unwrap_or(0),
                row("at").chars().skip(11).collect::<String>(),
                cell(row("tool")),
                cell(row("section")),
                cell(summary)
            ));
        }
        if !failures.is_empty() {
            out.push_str("\n## Failures\n\n");
            for f in &failures {
                out.push_str(&format!(
                    "- #{} {} at {}: {}\n",
                    f.get("seq").and_then(Value::as_u64).unwrap_or(0),
                    f.get("tool").and_then(Value::as_str).unwrap_or(""),
                    f.get("url").and_then(Value::as_str).unwrap_or(""),
                    f.get("error").and_then(Value::as_str).unwrap_or("")
                ));
            }
        }
        let with_calls: Vec<&Value> = lines
            .iter()
            .filter(|l| l.get("network").and_then(Value::as_array).map(|a| !a.is_empty()).unwrap_or(false))
            .collect();
        if !with_calls.is_empty() {
            out.push_str("\n## Network\n\n```mermaid\nsequenceDiagram\n    participant A as Agent\n    participant B as Browser\n    participant S as Server\n");
            let mut drawn = 0;
            for l in &with_calls {
                if drawn >= 40 {
                    break;
                }
                let action = l
                    .get("summary")
                    .and_then(Value::as_str)
                    .or_else(|| l.get("label").and_then(Value::as_str))
                    .unwrap_or("");
                out.push_str(&format!("    A->>B: {}\n", mermaid_text(action)));
                for c in l.get("network").and_then(Value::as_array).cloned().unwrap_or_default() {
                    let method = c.get("method").and_then(Value::as_str).unwrap_or("");
                    let path = c.get("path").and_then(Value::as_str).unwrap_or("");
                    let status = c.get("status").and_then(Value::as_u64).unwrap_or(0);
                    out.push_str(&format!("    B->>S: {} {}\n    S-->>B: {}\n", method, mermaid_text(path), status));
                    drawn += 2;
                }
            }
            out.push_str("```\n");
            out.push_str("\n| # | action | method | path | status | ms |\n|---|---|---|---|---|---|\n");
            for l in &with_calls {
                for c in l.get("network").and_then(Value::as_array).cloned().unwrap_or_default() {
                    out.push_str(&format!(
                        "| {} | {} | {} | {} | {} | {} |\n",
                        l.get("seq").and_then(Value::as_u64).unwrap_or(0),
                        cell(l.get("summary").and_then(Value::as_str).unwrap_or("")),
                        cell(c.get("method").and_then(Value::as_str).unwrap_or("")),
                        cell(c.get("path").and_then(Value::as_str).unwrap_or("")),
                        c.get("status").and_then(Value::as_u64).unwrap_or(0),
                        c.get("ms").and_then(Value::as_u64).unwrap_or(0)
                    ));
                }
            }
        }
        out.push_str("\n## Record\n\n```json\n");
        let record = json!({
            "store": store,
            "run": self.dir.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
            "started": self.started,
            "count": lines.len(),
            "failed": failures.len(),
            "steps": lines.iter().map(|l| json!({
                "seq": l.get("seq"),
                "at": l.get("at"),
                "tool": l.get("tool"),
                "ok": l.get("ok"),
                "ms": l.get("ms"),
                "section": l.get("section"),
                "url": l.get("url"),
                "summary": l.get("summary"),
                "error": l.get("error"),
                "screenshot": l.get("screenshot"),
                "network": l.get("network"),
            })).collect::<Vec<_>>(),
        });
        out.push_str(&serde_json::to_string_pretty(&record).unwrap_or_default());
        out.push_str("\n```\n");
        out
    }
}

fn append_line(file: &Path, line: &str) -> Result<()> {
    let mut f = OpenOptions::new().create(true).append(true).open(file)?;
    writeln!(f, "{line}")?;
    Ok(())
}

/// A cross-process lock on one run folder, held as an advisory exclusive lock
/// on a lock file. The kernel releases it if the process exits, so there is no
/// stale lock to reclaim and no lock file another process owns to delete.
struct RunLock {
    file: std::fs::File,
}

impl RunLock {
    fn acquire(dir: &Path) -> Result<Self> {
        let path = dir.join(".audit.lock");
        let file = OpenOptions::new().create(true).read(true).write(true).open(&path)?;
        let started = std::time::Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Self { file }),
                Err(std::fs::TryLockError::WouldBlock) => {}
                Err(std::fs::TryLockError::Error(e)) => {
                    return Err(AppError::new("session_lock", format!("could not lock {}: {e}", path.display())));
                }
            }
            if started.elapsed() > std::time::Duration::from_secs(10) {
                return Err(AppError::new("session_lock", format!("could not lock {} within 10 seconds", path.display())));
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}

impl Drop for RunLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

fn max_audit_seq(dir: &Path) -> u64 {
    fs::read_to_string(dir.join("audit.jsonl"))
        .map(|raw| {
            raw.lines()
                .filter_map(|l| serde_json::from_str::<Value>(l).ok())
                .filter_map(|v| v.get("seq").and_then(Value::as_u64))
                .max()
                .unwrap_or(0)
        })
        .unwrap_or(0)
}

fn max_reserved(dir: &Path) -> u64 {
    fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(|e| e.ok())
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().to_string();
                    name.strip_prefix(".seq-").and_then(|n| n.parse::<u64>().ok())
                })
                .max()
                .unwrap_or(0)
        })
        .unwrap_or(0)
}

fn count_lines(file: &Path) -> u64 {
    fs::read_to_string(file)
        .map(|raw| raw.lines().filter(|l| !l.trim().is_empty()).count() as u64)
        .unwrap_or(0)
}

fn count_files(dir: &Path) -> usize {
    fs::read_dir(dir).map(|d| d.filter_map(|e| e.ok()).count()).unwrap_or(0)
}

pub struct Pointer {
    pub dir: PathBuf,
    pub started_ms: u64,
}

/// Where the current run is remembered. A run kept under `BC_SESSIONS_ROOT`
/// remembers itself there, so tests never take over a person's current run.
fn pointer_path() -> PathBuf {
    match std::env::var_os("BC_SESSIONS_ROOT") {
        Some(root) => PathBuf::from(root).join("current.json"),
        None => config::home().join(".local/state/bigcommerce-manager/current.json"),
    }
}

pub fn read_pointer() -> Option<Pointer> {
    let raw = fs::read_to_string(pointer_path()).ok()?;
    let v: Value = serde_json::from_str(&raw).ok()?;
    Some(Pointer { dir: PathBuf::from(v.get("dir")?.as_str()?), started_ms: v.get("startedMs")?.as_u64()? })
}

pub fn write_pointer(dir: &Path) -> Result<()> {
    let path = pointer_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, json!({ "dir": dir.to_string_lossy(), "startedMs": now_ms() }).to_string())?;
    Ok(())
}

fn last_url_path() -> PathBuf {
    config::home().join(".local/state/bigcommerce-manager/last-url.txt")
}

/// Remember the page so the next process picks up where this one stopped.
/// Each CLI command starts its own browser, and a blank tab is not a session.
pub fn save_last_url(url: &str) {
    let path = last_url_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(path, url);
}

pub fn load_last_url() -> Option<String> {
    let url = fs::read_to_string(last_url_path()).ok()?;
    let url = url.trim().to_string();
    if url.is_empty() || url.starts_with("about:") { None } else { Some(url) }
}

pub fn clear_last_url() {
    let _ = fs::remove_file(last_url_path());
}

pub fn clear_pointer() {
    let _ = fs::remove_file(pointer_path());
}

pub fn slugify(s: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
        if out.len() >= 40 {
            break;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() { "step".to_string() } else { trimmed }
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn stamp_dir() -> String {
    let iso = iso_now();
    let date = iso.split('T').next().unwrap_or("1970-01-01");
    let time: String = iso
        .split('T')
        .nth(1)
        .unwrap_or("000000")
        .chars()
        .filter(|c| c.is_ascii_digit())
        .take(6)
        .collect();
    format!("{date}-{time}")
}

fn time_of(iso: &str) -> String {
    iso.split('T').nth(1).map(|t| t.chars().take(8).collect()).unwrap_or_default()
}

/// ISO 8601 UTC without pulling in a date library.
pub fn iso_now() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, (rem % 3600) / 60, rem % 60)
}

/// Howard Hinnant's days-to-civil conversion.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Mermaid labels: a colon or a newline would end the statement early.
fn mermaid_text(s: &str) -> String {
    s.replace([':', '\n'], " ")
        .replace('|', "/")
        .chars()
        .take(60)
        .collect()
}

/// Markdown table cell: pipes and newlines would break the table.
fn cell(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}

pub fn ffmpeg_path() -> Option<std::path::PathBuf> {
    if let Ok(path) = std::env::var("BC_FFMPEG") {
        let path = std::path::PathBuf::from(path);
        return path.exists().then_some(path);
    }
    let finder = if cfg!(target_os = "windows") { "where" } else { "which" };
    if let Ok(out) = std::process::Command::new(finder).arg("ffmpeg").output()
        && out.status.success()
    {
        let path = String::from_utf8_lossy(&out.stdout).lines().next().unwrap_or("").trim().to_string();
        if !path.is_empty() {
            return Some(std::path::PathBuf::from(path));
        }
    }
    // A winget install updates the user PATH, but this process keeps the old
    // one; look where winget links its tools.
    #[cfg(target_os = "windows")]
    if let Ok(base) = std::env::var("LOCALAPPDATA") {
        let candidate = std::path::PathBuf::from(base).join("Microsoft/WinGet/Links/ffmpeg.exe");
        if candidate.exists() {
            return Some(candidate);
        }
    }
    None
}

/// The exact command for this machine, so a missing video is one paste away.
pub fn ffmpeg_install_hint() -> String {
    if cfg!(target_os = "macos") {
        "brew install ffmpeg".to_string()
    } else if cfg!(target_os = "windows") {
        "winget install Gyan.FFmpeg".to_string()
    } else if std::path::Path::new("/usr/bin/apt-get").exists() {
        "sudo apt-get install -y ffmpeg".to_string()
    } else if std::path::Path::new("/usr/bin/dnf").exists() {
        "sudo dnf install -y ffmpeg".to_string()
    } else if std::path::Path::new("/usr/bin/pacman").exists() {
        "sudo pacman -S --noconfirm ffmpeg".to_string()
    } else {
        "install ffmpeg from https://ffmpeg.org/download.html".to_string()
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub fn list_sessions(limit: usize) -> Vec<String> {
    let Ok(entries) = fs::read_dir(config::sessions_root()) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    names.reverse();
    names
        .into_iter()
        .take(limit)
        .map(|n| config::sessions_root().join(n).to_string_lossy().to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_are_filesystem_safe() {
        assert_eq!(slugify("Click \"Add product\""), "click-add-product");
        assert_eq!(slugify("   "), "step");
        assert_eq!(slugify("a".repeat(80).as_str()).len(), 40);
    }

    #[test]
    fn civil_dates_match_the_epoch() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        // 2026-12-16 is 20803 days after the epoch.
        assert_eq!(civil_from_days(20_803), (2026, 12, 16));
    }

    #[test]
    fn iso_is_iso() {
        let now = iso_now();
        assert_eq!(now.len(), 20, "unexpected shape: {now}");
        assert!(now.ends_with('Z'));
        assert_eq!(now.as_bytes()[4], b'-');
        assert_eq!(now.as_bytes()[10], b'T');
    }

    fn test_session(label: &str) -> Result<Session> {
        static ROOT: std::sync::OnceLock<()> = std::sync::OnceLock::new();
        ROOT.get_or_init(|| {
            let root = std::env::temp_dir().join(format!("bcm-sessions-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            // Every test in this process then writes its runs under one folder
            // that is thrown away when the process ends.
            unsafe { std::env::set_var("BC_SESSIONS_ROOT", root) };
        });
        Session::create(&format!("{label}-{}", std::time::SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos()))
    }

    fn test_event(tool: &str, ok: bool, error: Option<&str>) -> Event {
        Event {
            tool: tool.to_string(),
            args: json!({}),
            ok,
            ms: 5,
            label: tool.to_string(),
            section: "products".to_string(),
            url: "https://store.test/manage/products".to_string(),
            summary: Some(format!("{tool} ran")),
            error: error.map(str::to_string),
            network: Vec::new(),
            undo: None,
            reverts: None,
        }
    }

    #[test]
    fn an_action_is_found_by_its_number_and_a_failed_one_is_refused() {
        let mut s = test_session("lookup-run").expect("session");
        s.event(test_event("goto", true, None), None).expect("event");
        s.event(test_event("type", false, Some("not_a_field")), None).expect("event");
        let found = s.action(1).expect("the first action");
        assert_eq!(found.get("tool").and_then(Value::as_str), Some("goto"));
        assert_eq!(s.action(2).unwrap_err(), "action 2 (type) failed, so there is nothing to put back");
        assert_eq!(s.action(3).unwrap_err(), "action 3 is not in this run");
    }

    fn revert_of(seq: u64) -> Event {
        let mut event = test_event("revert", true, None);
        event.reverts = Some(seq);
        event
    }

    #[test]
    fn an_action_with_no_reverts_is_its_own_newest_and_is_applied() {
        let mut s = test_session("revert-none-run").expect("session");
        s.event(test_event("type", true, None), None).expect("event");
        assert_eq!(s.chain_head(1), (1, false));
    }

    #[test]
    fn a_revert_makes_the_action_undone_and_itself_the_newest() {
        let mut s = test_session("revert-once-run").expect("session");
        s.event(test_event("type", true, None), None).expect("event");
        s.event(test_event("revert", false, Some("not_found")), None).expect("event");
        s.event(revert_of(1), None).expect("event");
        assert_eq!(s.chain_head(1), (3, true));
        assert_eq!(s.chain_head(3), (3, false));
    }

    #[test]
    fn a_reverted_revert_leaves_the_original_action_applied_again() {
        let mut s = test_session("revert-twice-run").expect("session");
        s.event(test_event("type", true, None), None).expect("event");
        s.event(revert_of(1), None).expect("event");
        s.event(revert_of(2), None).expect("event");
        assert_eq!(s.chain_head(1), (3, false));
        assert_eq!(s.chain_head(2), (3, true));
        s.event(revert_of(3), None).expect("event");
        assert_eq!(s.chain_head(1), (4, true));
    }

    #[test]
    fn an_audit_line_keeps_what_the_action_replaced_and_what_it_reverts() {
        let mut s = test_session("undo-line-run").expect("session");
        let mut event = test_event("type", true, None);
        event.undo = Some(json!({ "kind": "text", "name": "Name", "before": "", "after": "Orbit" }));
        event.reverts = Some(4);
        s.event(event, None).expect("event");
        let line = s.lines().first().cloned().expect("one line");
        assert_eq!(line.pointer("/undo/name").and_then(Value::as_str), Some("Name"));
        assert_eq!(line.get("reverts"), Some(&json!(4)));
    }

    #[test]
    fn the_html_report_is_dark_and_carries_the_logo() {
        let mut s = test_session("themed-report").expect("session");
        s.event(test_event("goto", true, None), None).expect("event");
        s.stop("https://store.test").expect("report");
        let html = fs::read_to_string(s.dir.join("report.html")).expect("report.html");
        assert!(html.contains("--bg:#121118"), "the report is not on the logo's dark background");
        assert!(html.contains("<svg class=\"logo\""), "the report carries no logo");
        assert!(!html.contains("prefers-color-scheme"), "the report still follows a light theme");
    }

    #[test]
    fn markdown_report_carries_a_table_a_failure_list_and_parseable_json() {
        let mut s = test_session("test-run").expect("session");
        s.event(test_event("goto", true, None), None).expect("event");
        s.event(test_event("click", false, Some("not_found: boom")), None).expect("event");
        let md = s.markdown("https://store.test", false);
        assert!(md.contains("| 1 |"), "{md}");
        assert!(md.contains("## Failures"));
        assert!(md.contains("not_found: boom"));
        let block = md.split("```json\n").nth(1).expect("json block");
        let body = block.split("\n```").next().expect("closing fence");
        let record: Value = serde_json::from_str(body).expect("record parses");
        assert_eq!(record["count"], 2);
        assert_eq!(record["failed"], 1);
        assert_eq!(record["steps"][1]["ok"], false);
        let _ = fs::remove_dir_all(&s.dir);
    }

    #[test]
    fn network_calls_become_a_sequence_and_a_table() {
        let mut s = test_session("test-net").expect("session");
        let mut ev = test_event("goto", true, None);
        ev.summary = Some("went to products".to_string());
        ev.network = vec![
            json!({ "method": "GET", "path": "/manage/products", "status": 200, "ms": 120, "kind": "Document" }),
            json!({ "method": "POST", "path": "/admin/index.php?ToDo=save", "status": 201, "ms": 40, "kind": "XHR" }),
        ];
        s.event(ev, None).expect("event");
        let md = s.markdown("https://store.test", false);
        assert!(md.contains("```mermaid"), "{md}");
        assert!(md.contains("B->>S: GET /manage/products"));
        assert!(md.contains("| 1 | went to products | POST | /admin/index.php?ToDo=save | 201 | 40 |"), "{md}");
        let block = md.split("```json\n").nth(1).expect("json block");
        let record: Value = serde_json::from_str(block.split("\n```").next().unwrap()).expect("parses");
        assert_eq!(record["steps"][0]["network"][0]["status"], 200);
        let _ = fs::remove_dir_all(&s.dir);
    }

    #[test]
    fn mermaid_labels_do_not_break_the_statement() {
        assert_eq!(mermaid_text("click: Save | now"), "click  Save / now");
    }

    #[test]
    fn markdown_cells_do_not_break_the_table() {
        assert_eq!(cell("a | b\nc"), "a \\| b c");
    }

    #[test]
    fn ffmpeg_hint_is_a_command() {
        let hint = ffmpeg_install_hint();
        assert!(!hint.is_empty());
        assert!(hint.contains("ffmpeg"));
    }

    #[test]
    fn report_escapes_markup_so_a_page_cannot_inject_html() {
        assert_eq!(esc("<script>&\"x\"</script>"), "&lt;script&gt;&amp;&quot;x&quot;&lt;/script&gt;");
    }
}

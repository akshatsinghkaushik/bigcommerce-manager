//! The live view: what the driven browser is showing, and what the agent just did.
//!
//! The manager already records both. The app reads the current run rather than
//! opening a second browser: frames arrive from the screencast the manager
//! captures, and the timeline is its audit log.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use base64::Engine as _;
use serde_json::{json, Value};

pub fn sessions_root() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_default()
        .join(".local/share/bigcommerce-manager/sessions")
}

/// Every recorded action of one run.
pub fn lines(run: &Path) -> Vec<Value> {
    let Ok(raw) = std::fs::read_to_string(run.join("audit.jsonl")) else { return Vec::new() };
    raw.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

pub fn current_run() -> Option<PathBuf> {
    let mut dirs: Vec<_> = std::fs::read_dir(sessions_root())
        .ok()?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_dir())
        .map(|e| e.path())
        .collect();
    dirs.sort();
    dirs.pop()
}

fn tail_lines(path: &Path, want: usize) -> Vec<Value> {
    let Ok(mut file) = std::fs::File::open(path) else { return Vec::new() };
    let Ok(len) = file.metadata().map(|m| m.len()) else { return Vec::new() };
    let start = len.saturating_sub(64 * 1024);
    let _ = file.seek(SeekFrom::Start(start));
    let mut buf = String::new();
    let _ = file.read_to_string(&mut buf);
    let mut lines: Vec<Value> = buf
        .lines()
        .filter(|l| l.trim_start().starts_with('{'))
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    let skip = lines.len().saturating_sub(want);
    lines.split_off(skip)
}

/// The newest recorded frame, as a data URL the webview can draw.
pub fn latest_frame(run: &Path) -> Option<String> {
    let frames = tail_lines(&run.join("frames.jsonl"), 1);
    let rel = frames.first()?.get("file")?.as_str()?;
    let path = run.join(rel);
    let bytes = std::fs::read(path).ok()?;
    let mime = if rel.ends_with(".png") { "image/png" } else { "image/jpeg" };
    Some(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

pub fn state() -> Value {
    let Some(run) = current_run() else {
        return json!({ "run": null, "frame": null, "steps": [], "counts": { "events": 0 } });
    };
    let steps = tail_lines(&run.join("audit.jsonl"), 60);
    let events = steps.len();
    let failed = steps.iter().filter(|s| s.get("ok").and_then(Value::as_bool) == Some(false)).count();
    json!({
        "run": run.file_name().map(|n| n.to_string_lossy().to_string()),
        "dir": run.to_string_lossy(),
        "frame": latest_frame(&run),
        "steps": steps,
        "counts": { "events": events, "failed": failed },
    })
}

/// The HTML report and the video the manager built, if the run has finished.
pub fn artifacts() -> Value {
    let Some(run) = current_run() else { return json!({}) };
    let has = |name: &str| run.join(name).exists();
    json!({
        "dir": run.to_string_lossy(),
        "reportHtml": if has("report.html") { Some(run.join("report.html").to_string_lossy().to_string()) } else { None },
        "reportMd": if has("report.md") { Some(run.join("report.md").to_string_lossy().to_string()) } else { None },
        "video": if has("video.mp4") { Some(run.join("video.mp4").to_string_lossy().to_string()) } else { None },
    })
}

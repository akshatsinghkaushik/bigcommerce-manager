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

/// The base URL the webview uses to read run files over our own protocol.
pub fn asset_base() -> &'static str {
    if cfg!(windows) { "http://bcm.localhost/" } else { "bcm://localhost/" }
}

fn kind_of(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".mp4") || lower.ends_with(".webm") || lower.ends_with(".mov") {
        return "video";
    }
    if lower.ends_with(".png") || lower.ends_with(".jpg") || lower.ends_with(".jpeg") || lower.ends_with(".gif") || lower.ends_with(".webp") || lower.ends_with(".svg") {
        return "image";
    }
    if lower.ends_with("report.html") || lower.ends_with("report.md") {
        return "report";
    }
    if lower.ends_with(".jsonl") || lower.ends_with(".json") || lower.ends_with(".log") || lower.ends_with(".txt") {
        return "log";
    }
    if lower.ends_with(".html") {
        return "page";
    }
    "file"
}

fn rank(kind: &str) -> u8 {
    match kind {
        "report" => 0,
        "video" => 1,
        "log" => 2,
        "image" => 3,
        _ => 4,
    }
}

/// Every file the run produced, relative to its folder, with a size and kind.
fn list_files(run: &Path) -> Vec<Value> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<Value>, depth: usize) {
        if depth > 4 || out.len() >= 500 {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else { continue };
            let Ok(rel) = path.strip_prefix(root) else { continue };
            let name = rel.to_string_lossy().replace('\\', "/");
            if meta.is_dir() {
                walk(root, &path, out, depth + 1);
            } else if meta.is_file() {
                let kind = kind_of(&name);
                out.push(json!({ "name": name, "bytes": meta.len(), "kind": kind, "_rank": rank(kind) }));
            }
        }
    }
    let mut files = Vec::new();
    if run.exists() {
        walk(run, run, &mut files, 0);
    }
    files.sort_by(|a, b| {
        let key = |v: &Value| (v["_rank"].as_u64().unwrap_or(9), v["name"].as_str().unwrap_or("").to_string());
        key(a).cmp(&key(b))
    });
    for file in &mut files {
        if let Some(map) = file.as_object_mut() {
            map.remove("_rank");
        }
    }
    files
}

/// The report, video, log and every asset of the current run, for the viewer
/// in the window.
pub fn artifacts() -> Value {
    let Some(run) = current_run() else {
        return json!({ "dir": null, "name": null, "base": asset_base(), "files": [], "steps": [], "session": null });
    };
    let has = |name: &str| run.join(name).exists();
    let text = |name: &str| std::fs::read_to_string(run.join(name)).ok();
    let session = text("session.json").and_then(|raw| serde_json::from_str::<Value>(&raw).ok());
    let mut steps = lines(&run);
    if steps.len() > 500 {
        steps = steps.split_off(steps.len() - 500);
    }
    json!({
        "dir": run.to_string_lossy(),
        "name": run.file_name().map(|n| n.to_string_lossy().to_string()),
        "base": asset_base(),
        "reportHtml": if has("report.html") { Some(run.join("report.html").to_string_lossy().to_string()) } else { None },
        "reportMd": if has("report.md") { Some(run.join("report.md").to_string_lossy().to_string()) } else { None },
        "video": if has("video.mp4") { Some(run.join("video.mp4").to_string_lossy().to_string()) } else { None },
        "report": if has("report.html") { Some("report.html") } else { None },
        "markdown": text("report.md"),
        "videoRel": if has("video.mp4") { Some("video.mp4") } else { None },
        "files": list_files(&run),
        "steps": steps,
        "session": session,
    })
}

/// Read a text file of the current run for the log viewer. Only paths inside
/// the run folder, and only up to 2 MB.
pub fn run_text(name: &str) -> Result<String, String> {
    let run = current_run().ok_or("No run yet")?;
    let root = run.canonicalize().map_err(|e| e.to_string())?;
    let path = run.join(name).canonicalize().map_err(|e| e.to_string())?;
    if !path.starts_with(&root) {
        return Err("that file is outside the run".to_string());
    }
    let meta = std::fs::metadata(&path).map_err(|e| e.to_string())?;
    if meta.len() > 2 * 1024 * 1024 {
        return Err(format!("{} is too large to show here ({} MB)", name, meta.len() / 1024 / 1024));
    }
    std::fs::read_to_string(&path).map_err(|e| e.to_string())
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(byte) = u8::from_str_radix(&raw[i + 1..i + 3], 16) {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn mime_of(path: &Path) -> &'static str {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "html" => "text/html; charset=utf-8",
        "md" => "text/markdown; charset=utf-8",
        "json" | "jsonl" => "application/json; charset=utf-8",
        "txt" | "log" => "text/plain; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        _ => "application/octet-stream",
    }
}

/// Serve one file of the current run over the `bcm://` protocol. Video players
/// ask for byte ranges, so a Range header gets a 206 with that slice.
pub fn serve_asset(request_path: &str, range: Option<&str>) -> tauri::http::Response<Vec<u8>> {
    let Some(run) = current_run() else {
        return tauri::http::Response::builder()
            .status(tauri::http::StatusCode::NOT_FOUND)
            .body(b"no run yet".to_vec())
            .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()));
    };
    serve_from(&run, request_path, range)
}

fn serve_from(run: &Path, request_path: &str, range: Option<&str>) -> tauri::http::Response<Vec<u8>> {
    use tauri::http::{header, Response, StatusCode};
    let not_found = |why: &str| {
        Response::builder()
            .status(StatusCode::NOT_FOUND)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(why.as_bytes().to_vec())
            .unwrap_or_else(|_| Response::new(Vec::new()))
    };
    let Ok(root) = run.canonicalize() else { return not_found("no run folder") };
    let rel = percent_decode(request_path.trim_start_matches('/'));
    if rel.is_empty() || rel.contains("..") {
        return not_found("not a run file");
    }
    let Ok(path) = run.join(&rel).canonicalize() else { return not_found("not a run file") };
    if !path.starts_with(&root) || !path.is_file() {
        return not_found("not a run file");
    }
    let Ok(bytes) = std::fs::read(&path) else { return not_found("could not read the file") };
    let mime = mime_of(&path);
    let mut builder = Response::builder()
        .header(header::CONTENT_TYPE, mime)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*");
    if let Some(spec) = range.and_then(|r| r.strip_prefix("bytes=")) {
        let (start, end) = spec.split_once('-').unwrap_or((spec, ""));
        let total = bytes.len() as u64;
        let start: u64 = start.trim().parse().unwrap_or(0);
        let end: u64 = if end.trim().is_empty() { total.saturating_sub(1) } else { end.trim().parse().unwrap_or(total.saturating_sub(1)) };
        if start >= total || start > end {
            return Response::builder().status(StatusCode::RANGE_NOT_SATISFIABLE).body(Vec::new()).unwrap_or_else(|_| Response::new(Vec::new()));
        }
        let end = end.min(total.saturating_sub(1));
        let slice = bytes[start as usize..=end as usize].to_vec();
        builder = builder
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{total}"));
        return builder.body(slice).unwrap_or_else(|_| Response::new(Vec::new()));
    }
    builder.status(StatusCode::OK).body(bytes).unwrap_or_else(|_| Response::new(Vec::new()))
}

#[cfg(test)]
mod tests {
    use super::{percent_decode, serve_from};

    #[test]
    fn a_percent_encoded_name_is_decoded() {
        assert_eq!(percent_decode("steps/001-go%20to.png"), "steps/001-go to.png");
        assert_eq!(percent_decode("plain"), "plain");
    }

    #[test]
    fn a_run_file_is_served_with_range_and_nothing_outside_the_run() {
        let run = std::env::temp_dir().join("bcm-live-serve");
        let _ = std::fs::remove_dir_all(&run);
        std::fs::create_dir_all(run.join("steps")).unwrap();
        std::fs::write(run.join("video.mp4"), b"0123456789").unwrap();
        std::fs::write(run.join("steps/a b.png"), b"png").unwrap();

        let full = serve_from(&run, "/video.mp4", None);
        assert_eq!(full.status(), 200);
        assert_eq!(full.headers().get("content-type").unwrap(), "video/mp4");
        assert_eq!(full.body(), b"0123456789");

        let part = serve_from(&run, "/video.mp4", Some("bytes=2-4"));
        assert_eq!(part.status(), 206);
        assert_eq!(part.headers().get("content-range").unwrap(), "bytes 2-4/10");
        assert_eq!(part.body(), b"234");

        let decoded = serve_from(&run, "/steps/a%20b.png", None);
        assert_eq!(decoded.status(), 200);
        assert_eq!(decoded.headers().get("content-type").unwrap(), "image/png");

        assert_eq!(serve_from(&run, "/../secret", None).status(), 404);
        assert_eq!(serve_from(&run, "/missing.txt", None).status(), 404);
        let _ = std::fs::remove_dir_all(&run);
    }
}

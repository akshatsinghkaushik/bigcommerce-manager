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
    let mut start = len.saturating_sub(64 * 1024);
    let mut partial = false;
    // Never start inside a line or a multi-byte character: a partial line is
    // dropped rather than failing the whole read.
    if start > 0 {
        let mut previous = [0u8; 1];
        let at_boundary = file
            .seek(SeekFrom::Start(start - 1))
            .and_then(|_| file.read_exact(&mut previous))
            .is_ok()
            && previous[0] == b'\n';
        if !at_boundary {
            partial = true;
        }
    }
    let _ = file.seek(SeekFrom::Start(start));
    let mut buf = Vec::new();
    if file.read_to_end(&mut buf).is_err() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&buf);
    let mut lines: Vec<Value> = text
        .lines()
        .skip(usize::from(partial))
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
    let Ok(meta) = std::fs::metadata(&path) else { return not_found("could not read the file") };
    let total = meta.len();
    let mime = mime_of(&path);
    let mut builder = Response::builder()
        .header(header::CONTENT_TYPE, mime)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*");
    if let Some(span) = range.and_then(|r| r.strip_prefix("bytes=")).map(|spec| parse_range(spec, total)) {
        match span {
            ByteRange::Unsatisfiable => {
                return Response::builder()
                    .status(StatusCode::RANGE_NOT_SATISFIABLE)
                    .header(header::CONTENT_RANGE, format!("bytes */{total}"))
                    .body(Vec::new())
                    .unwrap_or_else(|_| Response::new(Vec::new()));
            }
            ByteRange::Span(start, end) => {
                // Read only the requested bytes, so seeking a large video does
                // not read the whole file.
                let Ok(mut file) = std::fs::File::open(&path) else { return not_found("could not read the file") };
                let length = (end - start + 1) as usize;
                let mut slice = vec![0u8; length];
                let read = file
                    .seek(SeekFrom::Start(start))
                    .and_then(|_| file.read_exact(&mut slice));
                if read.is_err() {
                    return not_found("could not read the file");
                }
                builder = builder
                    .status(StatusCode::PARTIAL_CONTENT)
                    .header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{total}"));
                return builder.body(slice).unwrap_or_else(|_| Response::new(Vec::new()));
            }
            ByteRange::Full => {}
        }
    }
    let Ok(bytes) = std::fs::read(&path) else { return not_found("could not read the file") };
    builder.status(StatusCode::OK).body(bytes).unwrap_or_else(|_| Response::new(Vec::new()))
}

enum ByteRange {
    Full,
    Unsatisfiable,
    Span(u64, u64),
}

/// Parse one `Range: bytes=...` value against a known file length. A malformed
/// range is ignored and the whole file is served.
fn parse_range(spec: &str, total: u64) -> ByteRange {
    let spec = spec.split(',').next().unwrap_or("").trim();
    let Some((start_raw, end_raw)) = spec.split_once('-') else { return ByteRange::Full };
    let (start_raw, end_raw) = (start_raw.trim(), end_raw.trim());
    if start_raw.is_empty() {
        // A suffix range asks for the last N bytes.
        let Ok(n) = end_raw.parse::<u64>() else { return ByteRange::Full };
        if n == 0 || total == 0 {
            return ByteRange::Unsatisfiable;
        }
        return ByteRange::Span(total.saturating_sub(n), total - 1);
    }
    let Ok(start) = start_raw.parse::<u64>() else { return ByteRange::Full };
    let parsed_end = if end_raw.is_empty() {
        None
    } else {
        match end_raw.parse::<u64>() {
            Ok(end) => Some(end),
            Err(_) => return ByteRange::Full,
        }
    };
    if start >= total {
        return ByteRange::Unsatisfiable;
    }
    let end = parsed_end.map(|end| end.min(total.saturating_sub(1))).unwrap_or(total.saturating_sub(1));
    if start > end {
        return ByteRange::Unsatisfiable;
    }
    ByteRange::Span(start, end)
}

#[cfg(test)]
mod tests {
    use super::{parse_range, percent_decode, serve_from, ByteRange};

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

    #[test]
    fn suffix_ranges_and_malformed_ranges_are_handled() {
        let run = std::env::temp_dir().join("bcm-live-suffix");
        let _ = std::fs::remove_dir_all(&run);
        std::fs::create_dir_all(&run).unwrap();
        std::fs::write(run.join("video.mp4"), b"0123456789").unwrap();

        let tail = serve_from(&run, "/video.mp4", Some("bytes=-3"));
        assert_eq!(tail.status(), 206);
        assert_eq!(tail.headers().get("content-range").unwrap(), "bytes 7-9/10");
        assert_eq!(tail.body(), b"789");

        assert!(matches!(parse_range("-0", 10), ByteRange::Unsatisfiable));
        assert_eq!(serve_from(&run, "/video.mp4", Some("bytes=-0")).status(), 416);
        assert_eq!(serve_from(&run, "/video.mp4", Some("bytes=-20")).body(), b"0123456789");

        // A malformed range is ignored and the whole file is returned.
        assert!(matches!(parse_range("abc-", 10), ByteRange::Full));
        assert!(matches!(parse_range("2-xyz", 10), ByteRange::Full));
        let whole = serve_from(&run, "/video.mp4", Some("bytes=abc-"));
        assert_eq!(whole.status(), 200);
        assert_eq!(whole.body(), b"0123456789");
        let _ = std::fs::remove_dir_all(&run);
    }

    #[test]
    fn a_tail_that_starts_inside_a_character_or_line_keeps_the_whole_lines() {
        let run = std::env::temp_dir().join("bcm-live-tail");
        let _ = std::fs::remove_dir_all(&run);
        std::fs::create_dir_all(&run).unwrap();
        let mut bytes = Vec::new();
        for i in 0..4000 {
            let word = if i == 3999 { "ééé" } else { "aaaa" };
            bytes.extend_from_slice(format!("{{\"seq\":{i},\"text\":\"{word}\"}}\n").as_bytes());
        }
        std::fs::write(run.join("audit.jsonl"), &bytes).unwrap();
        let tail = super::tail_lines(&run.join("audit.jsonl"), 5);
        assert_eq!(tail.len(), 5);
        assert_eq!(tail.last().unwrap()["seq"], 3999);
        let _ = std::fs::remove_dir_all(&run);
    }
}

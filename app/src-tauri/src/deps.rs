//! What the app needs at runtime that does not ship inside it: Chrome, ffmpeg
//! and the llama.cpp server. Each check returns the same shape, so the settings
//! screen is one list.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::llama;
use super::ops::OpHandle;

const LLAMA_RELEASES: &str = "https://api.github.com/repos/ggml-org/llama.cpp/releases?per_page=20";
const CHROME_URL: &str = "https://www.google.com/chrome/";

pub fn platform() -> &'static str {
    if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") { "macos-arm64" } else { "macos-x64" }
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    }
}

/// The one llama.cpp archive that fits a platform, and how it is packed.
pub fn server_asset(platform: &str) -> Option<(&'static str, Archive)> {
    match platform {
        "macos-arm64" => Some(("bin-macos-arm64.tar.gz", Archive::Tar)),
        "windows" => Some(("bin-win-cpu-x64.zip", Archive::Zip)),
        "linux" => Some(("bin-ubuntu-x64.tar.gz", Archive::Tar)),
        _ => None,
    }
}

/// llama.cpp publishes one release per build, tagged with its build number, and
/// also releases that carry no binaries. The newest build with the archive wins.
pub fn pick_server_asset(releases: &[Value], suffix: &str) -> Option<(String, String)> {
    releases
        .iter()
        .filter(|r| r.get("tag_name").and_then(Value::as_str).is_some_and(|t| t.starts_with('b')))
        .find_map(|r| {
            let asset = r.get("assets")?.as_array()?.iter().find(|a| {
                a.get("name").and_then(Value::as_str).is_some_and(|n| n.ends_with(suffix))
            })?;
            let tag = r.get("tag_name").and_then(Value::as_str)?.to_string();
            let url = asset.get("browser_download_url").and_then(Value::as_str)?.to_string();
            Some((tag, url))
        })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Archive {
    Tar,
    Zip,
}

/// The directories a desktop session leaves out of `PATH` but tools live in.
fn extra_path_dirs() -> Vec<PathBuf> {
    if cfg!(target_os = "macos") {
        return vec![PathBuf::from("/opt/homebrew/bin"), PathBuf::from("/usr/local/bin")];
    }
    Vec::new()
}

pub fn search_path() -> std::ffi::OsString {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    dirs.extend(extra_path_dirs());
    std::env::join_paths(dirs).unwrap_or_default()
}

pub fn which(name: &str) -> Option<PathBuf> {
    for dir in std::env::split_paths(&search_path()) {
        for candidate in [dir.join(name), dir.join(format!("{name}.exe"))] {
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

pub fn chrome_path() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("BC_CHROME") {
        let path = PathBuf::from(explicit);
        if path.exists() {
            return Some(path);
        }
    }
    let candidates: Vec<&str> = if cfg!(target_os = "macos") {
        vec!["/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", "/Applications/Chromium.app/Contents/MacOS/Chromium"]
    } else if cfg!(windows) {
        vec![r"C:\Program Files\Google\Chrome\Application\chrome.exe", r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe"]
    } else {
        vec!["/usr/bin/google-chrome", "/usr/bin/chromium", "/usr/bin/chromium-browser"]
    };
    let known = candidates.iter().map(PathBuf::from).find(|p| p.exists());
    known.or_else(|| ["google-chrome", "chromium", "chrome"].iter().find_map(|n| which(n)))
}

fn chrome_command() -> String {
    if cfg!(target_os = "macos") {
        "brew install --cask google-chrome".into()
    } else if cfg!(windows) {
        "winget install --id Google.Chrome".into()
    } else {
        "sudo apt install google-chrome-stable".into()
    }
}

/// The package managers that need no administrator password, in the order to
/// try them. The rest get a command the user runs.
fn silent_ffmpeg_installs() -> Vec<(&'static str, Vec<&'static str>)> {
    if cfg!(target_os = "macos") {
        vec![("brew", vec!["install", "ffmpeg"])]
    } else if cfg!(windows) {
        vec![("winget", vec!["install", "--id", "Gyan.FFmpeg"]), ("scoop", vec!["install", "ffmpeg"])]
    } else {
        Vec::new()
    }
}

fn ffmpeg_command() -> String {
    if cfg!(windows) {
        "winget install --id Gyan.FFmpeg".into()
    } else if Path::new("/usr/bin/apt-get").exists() {
        "sudo apt-get install -y ffmpeg".into()
    } else if Path::new("/usr/bin/dnf").exists() {
        "sudo dnf install -y ffmpeg".into()
    } else if Path::new("/usr/bin/pacman").exists() {
        "sudo pacman -S --noconfirm ffmpeg".into()
    } else {
        "install ffmpeg from https://ffmpeg.org/download.html".into()
    }
}

pub fn status() -> Value {
    let chrome = chrome_path();
    let ffmpeg = which("ffmpeg");
    let llama_bin = llama::server_binary();
    let llama_archive = server_asset(platform()).map(|(s, _)| s.to_string());
    json!({
        "platform": platform(),
        "deps": [
            {
                "name": "chrome",
                "label": "Chrome",
                "ok": chrome.is_some(),
                "detail": chrome.map(|p| p.display().to_string()).unwrap_or("not found".into()),
                "action": "open download page",
                "command": chrome_command(),
                "url": CHROME_URL,
                "note": "The agent drives this browser. The app does not install it for you.",
            },
            {
                "name": "ffmpeg",
                "label": "ffmpeg",
                "ok": ffmpeg.is_some(),
                "detail": ffmpeg.map(|p| p.display().to_string()).unwrap_or("not found".into()),
                "action": if silent_ffmpeg_installs().is_empty() { "show command" } else { "install" },
                "command": ffmpeg_command(),
                "note": "Turns each run's frames into its video. Without it a run still records, but has no video.",
            },
            {
                "name": "llama-server",
                "label": "llama.cpp server",
                "ok": llama_bin.exists(),
                "detail": llama_bin.display().to_string(),
                "action": "install",
                "note": if llama_archive.is_some() {
                    "Runs the chat model on this machine. Downloaded from the llama.cpp releases."
                } else {
                    "llama.cpp publishes no server build for Intel Macs. Install llama.cpp yourself and the app will use it."
                },
            }
        ]
    })
}

/// Install one dependency. An `Err` means the user has to do the step, and
/// carries the instruction.
pub async fn install(kind: &str, op: &OpHandle) -> Result<Value, String> {
    match kind {
        "chrome" => Err(format!("Chrome has to be installed by you. Run: {}", chrome_command())),
        "ffmpeg" => install_ffmpeg(op).await,
        "llama-server" => install_server(op).await,
        other => Err(format!("unknown dependency {other}")),
    }
}

async fn install_ffmpeg(op: &OpHandle) -> Result<Value, String> {
    if which("ffmpeg").is_some() {
        return Ok(json!({ "ok": true, "message": "ffmpeg is installed" }));
    }
    for (program, args) in silent_ffmpeg_installs() {
        let Some(path) = which(program) else { continue };
        op.line("info", &format!("running {} {}", program, args.join(" ")));
        let status = std::process::Command::new(path)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        if let Ok(code) = status {
            if code.success() && which("ffmpeg").is_some() {
                return Ok(json!({ "ok": true, "message": "ffmpeg installed" }));
            }
            op.line("error", &format!("{} exited with {}", program, code));
        }
    }
    Err(format!("ffmpeg could not be installed by the app. Run: {}", ffmpeg_command()))
}

async fn install_server(op: &OpHandle) -> Result<Value, String> {
    let (suffix, archive) = server_asset(platform()).ok_or_else(|| {
        "llama.cpp publishes no server build for Intel Macs. Install llama.cpp yourself and the app will use it.".to_string()
    })?;
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(reqwest::header::USER_AGENT, reqwest::header::HeaderValue::from_static("bigcommerce-manager"));
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .default_headers(headers)
        .build()
        .map_err(|e| e.to_string())?;
    let response = client
        .get(LLAMA_RELEASES)
        .send()
        .await
        .map_err(|e| format!("could not read the llama.cpp releases: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("the llama.cpp releases answered {}", response.status()));
    }
    let releases: Vec<Value> = response.json().await.map_err(|e| e.to_string())?;
    let (tag, url) = pick_server_asset(&releases, suffix).ok_or("no llama.cpp release carries a server for this platform")?;
    let name = format!("llama-{tag}.{suffix}");
    let archive_path = llama::data_dir().join(&name);
    op.line("info", &format!("downloading llama.cpp {tag}"));
    llama::download(&url, &archive_path, |seen, total| op.progress(seen, total)).await?;
    let dir = llama::data_dir().join("llama.cpp");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    unpack(archive, &archive_path, &dir)?;
    let binary = llama::find_server(&dir).ok_or_else(|| format!("the {tag} archive held no {}", llama::server_file_name()))?;
    make_executable(&binary)?;
    let kept = binary.parent().map(std::path::Path::to_path_buf);
    for entry in std::fs::read_dir(&dir).into_iter().flatten().filter_map(Result::ok) {
        let path = entry.path();
        if Some(path.as_path()) != kept.as_deref() && path.is_dir() {
            let _ = std::fs::remove_dir_all(path);
        }
    }
    let _ = std::fs::remove_file(&archive_path);
    Ok(json!({ "ok": true, "message": format!("llama.cpp {tag} installed") }))
}

fn make_executable(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(path).map_err(|e| e.to_string())?.permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(path, perms).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// A path inside a single-quoted PowerShell string. An apostrophe is written
/// as two apostrophes, so a user directory such as `O'Connor` stays intact.
fn powershell_quote(path: &Path) -> String {
    path.display().to_string().replace('\'', "''")
}

/// Unpack with the platform tool: `tar` and `unzip` on unix, PowerShell on
/// Windows. Both are present by default, and neither needs a crate.
fn unpack(archive: Archive, path: &Path, target: &Path) -> Result<(), String> {
    let status = match archive {
        Archive::Tar => std::process::Command::new("tar").arg("-xzf").arg(path).arg("-C").arg(target).status(),
        Archive::Zip if cfg!(windows) => std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", &format!(
                "Expand-Archive -Force -Path '{}' -DestinationPath '{}'",
                powershell_quote(path),
                powershell_quote(target)
            )])
            .status(),
        Archive::Zip => std::process::Command::new("unzip").arg("-qo").arg(path).arg("-d").arg(target).status(),
    };
    match status {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("unpacking exited with {s}")),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{pick_server_asset, powershell_quote, server_asset, Archive};

    fn release(tag: &str, assets: &[(&str, &str)]) -> serde_json::Value {
        json!({
            "tag_name": tag,
            "assets": assets.iter().map(|(name, url)| json!({ "name": name, "browser_download_url": url })).collect::<Vec<_>>(),
        })
    }

    #[test]
    fn the_newest_build_with_the_archive_is_chosen_over_a_binary_less_release() {
        let releases = [
            release("v9.9.9", &[("nightly-tag.txt", "https://example.test/nightly-tag.txt")]),
            release("b13590", &[("llama-b13590-bin-macos-arm64.tar.gz", "https://example.test/arm64")]),
            release("b13580", &[("llama-b13580-bin-macos-arm64.tar.gz", "https://example.test/old")]),
        ];
        let (tag, url) = pick_server_asset(&releases, "bin-macos-arm64.tar.gz").expect("a build carries the archive");
        assert_eq!((tag.as_str(), url.as_str()), ("b13590", "https://example.test/arm64"));
    }

    #[test]
    fn a_build_without_the_platform_archive_is_skipped() {
        let releases = [
            release("b13590", &[("llama-b13590-bin-ubuntu-x64.tar.gz", "https://example.test/linux")]),
            release("b13580", &[("llama-b13580-bin-macos-arm64.tar.gz", "https://example.test/mac")]),
        ];
        let (_, url) = pick_server_asset(&releases, "bin-macos-arm64.tar.gz").expect("an older build has it");
        assert_eq!(url, "https://example.test/mac");
    }

    #[test]
    fn no_release_with_the_archive_means_none() {
        let releases = [release("v9.9.9", &[("nightly-tag.txt", "https://example.test/nightly-tag.txt")])];
        assert!(pick_server_asset(&releases, "bin-macos-arm64.tar.gz").is_none());
        assert!(pick_server_asset(&[], "bin-macos-arm64.tar.gz").is_none());
    }

    #[test]
    fn powershell_paths_escape_apostrophes_and_leave_other_paths_alone() {
        assert_eq!(powershell_quote(std::path::Path::new("/tmp/plain/a.zip")), "/tmp/plain/a.zip");
        assert_eq!(powershell_quote(std::path::Path::new("C:\\Users\\O'Connor\\a.zip")), "C:\\Users\\O''Connor\\a.zip");
    }

    #[test]
    fn each_platform_that_llama_cpp_builds_for_has_an_archive() {
        assert_eq!(server_asset("macos-arm64"), Some(("bin-macos-arm64.tar.gz", Archive::Tar)));
        assert_eq!(server_asset("windows"), Some(("bin-win-cpu-x64.zip", Archive::Zip)));
        assert_eq!(server_asset("linux"), Some(("bin-ubuntu-x64.tar.gz", Archive::Tar)));
        assert_eq!(server_asset("macos-x64"), None);
    }
}

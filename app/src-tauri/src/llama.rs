//! The model server: a llama.cpp binary the app starts, and the files it downloads.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter as _};

pub const SERVER_PORT: u16 = 8081;
pub const DEFAULT_MODEL_URL: &str =
    "https://huggingface.co/bartowski/Qwen2.5-7B-Instruct-GGUF/resolve/main/Qwen2.5-7B-Instruct-Q4_K_M.gguf";
const LOG_LINES: usize = 200;

pub fn data_dir() -> PathBuf {
    dirs::data_dir().unwrap_or_default().join("bigcommerce-manager")
}

pub fn models_dir() -> PathBuf {
    data_dir().join("models")
}

/// The copy the app downloaded, then one on `PATH` (Homebrew installs it there).
/// A llama.cpp archive unpacks into a folder named after its build, with the
/// server beside the libraries it loads, so the server can sit one level down.
pub fn server_binary() -> PathBuf {
    if let Some(path) = downloaded_server() {
        return path;
    }
    // The desktop session's PATH is short, so use the same search path as the
    // rest of the app (it adds Homebrew's folders on macOS).
    let path = super::deps::search_path();
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(server_file_name());
        if candidate.is_file() {
            return candidate;
        }
    }
    server_dir().join(server_file_name())
}

fn server_dir() -> PathBuf {
    data_dir().join("llama.cpp")
}

/// Find the server in a folder, directly in it or in the newest folder inside it.
pub fn find_server(dir: &std::path::Path) -> Option<PathBuf> {
    let direct = dir.join(server_file_name());
    if direct.is_file() {
        return Some(direct);
    }
    let mut inside: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir() && path.join(server_file_name()).is_file())
        .collect();
    inside.sort_by_key(|path| std::fs::metadata(path).and_then(|m| m.modified()).ok());
    inside.pop().map(|path| path.join(server_file_name()))
}

fn downloaded_server() -> Option<PathBuf> {
    find_server(&server_dir())
}

pub fn server_file_name() -> String {
    if cfg!(windows) { "llama-server.exe".into() } else { "llama-server".into() }
}

/// `BCM_SERVER_PORT` moves the model server, so an evaluation run does not take
/// the port the app is using.
pub fn server_port() -> u16 {
    std::env::var("BCM_SERVER_PORT").ok().and_then(|v| v.parse().ok()).unwrap_or(SERVER_PORT)
}

pub fn endpoint(path: &str) -> String {
    format!("http://127.0.0.1:{}{path}", server_port())
}

/// Is a model server answering on the port, whoever started it?
pub async fn server_answers() -> bool {
    let Ok(client) = reqwest::Client::builder().timeout(Duration::from_secs(2)).build() else {
        return false;
    };
    client.get(endpoint("/health")).send().await.map(|r| r.status().is_success()).unwrap_or(false)
}

/// The name the running server reports for the file it serves.
pub async fn served_model() -> Option<String> {
    let body: Value = reqwest::get(endpoint("/v1/models")).await.ok()?.json().await.ok()?;
    body.pointer("/data/0/id").and_then(Value::as_str).map(str::to_string)
}

pub struct Model {
    app: AppHandle,
    child: Mutex<Option<Child>>,
    log: Arc<Mutex<VecDeque<String>>>,
}

impl Model {
    pub fn new(app: AppHandle) -> Self {
        Self { app, child: Mutex::new(None), log: Arc::new(Mutex::new(VecDeque::new())) }
    }

    pub fn is_running(&self) -> bool {
        let Ok(mut guard) = self.child.lock() else { return false };
        guard.as_mut().map(|c| matches!(c.try_wait(), Ok(None))).unwrap_or(false)
    }

    pub fn last_log(&self) -> Vec<String> {
        self.log.lock().map(|l| l.iter().cloned().collect()).unwrap_or_default()
    }

    /// Start llama-server on `model`, if a server is not already on the port.
    pub fn start(&self, model: &std::path::Path) -> Result<String, String> {
        let mut guard = self.child.lock().map_err(|e| e.to_string())?;
        if guard.as_mut().map(|c| matches!(c.try_wait(), Ok(None))).unwrap_or(false) {
            return Ok("already running".into());
        }
        if !server_binary().exists() {
            return Err("llama-server is not installed yet. Install it from Settings.".into());
        }
        self.log.lock().map_err(|e| e.to_string())?.clear();
        let mut command = Command::new(server_binary());
        command
            .arg("-m")
            .arg(model)
            .arg("--port")
            .arg(server_port().to_string())
            .arg("--host")
            .arg("127.0.0.1")
            .arg("--jinja")
            .arg("-c")
            .arg("16384")
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|e| format!("llama-server could not start: {e}"))?;
        let stderr = child.stderr.take().expect("piped stderr");
        *guard = Some(child);
        drop(guard);
        let app = self.app.clone();
        let log = Arc::clone(&self.log);
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if let Ok(mut lines) = log.lock() {
                    if lines.len() == LOG_LINES {
                        lines.pop_front();
                    }
                    lines.push_back(line.clone());
                }
                let _ = app.emit("model:log", json!({ "line": line }));
            }
        });
        Ok(format!("started on port {}", server_port()))
    }

    pub fn stop(&self) {
        let Ok(mut guard) = self.child.lock() else { return };
        if let Some(mut child) = guard.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Download a file to a path, reporting bytes as it goes. The file lands
/// under its own name only once the last byte is written.
pub async fn download(
    url: &str,
    target: &std::path::Path,
    mut progress: impl FnMut(u64, Option<u64>),
) -> Result<(), String> {
    if let Some(dir) = target.parent() {
        tokio::fs::create_dir_all(dir).await.map_err(|e| e.to_string())?;
    }
    let response = reqwest::get(url).await.map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("{url} answered {}", response.status()));
    }
    let total = response.content_length();
    let tmp = target.with_extension("part");
    let mut file = tokio::fs::File::create(&tmp).await.map_err(|e| e.to_string())?;
    let mut stream = response.bytes_stream();
    use futures_util::StreamExt;
    use tokio::io::AsyncWriteExt;
    let mut seen = 0u64;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| e.to_string())?;
        file.write_all(&chunk).await.map_err(|e| e.to_string())?;
        seen += chunk.len() as u64;
        progress(seen, total);
    }
    file.flush().await.map_err(|e| e.to_string())?;
    tokio::fs::rename(&tmp, target).await.map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::find_server;

    #[test]
    fn the_server_is_found_directly_in_the_folder() {
        let dir = std::env::temp_dir().join("bcm-find-server-direct");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(super::server_file_name()), "x").unwrap();
        assert_eq!(find_server(&dir), Some(dir.join(super::server_file_name())));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_server_is_found_inside_a_build_folder() {
        let dir = std::env::temp_dir().join("bcm-find-server-build");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("llama-b2")).unwrap();
        std::fs::write(dir.join("llama-b2").join(super::server_file_name()), "x").unwrap();
        assert_eq!(find_server(&dir), Some(dir.join("llama-b2").join(super::server_file_name())));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_with_no_server_anywhere_holds_none() {
        let dir = std::env::temp_dir().join("bcm-find-server-none");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(find_server(&dir), None);
        assert_eq!(find_server(&dir.join("missing")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

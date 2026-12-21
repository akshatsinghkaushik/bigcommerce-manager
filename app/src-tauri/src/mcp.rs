//! MCP client for the manager binary.
//!
//! The app does not reimplement driving the control panel: it starts the same
//! `bigcommerce-manager` binary the CLI and every other harness use, and speaks
//! MCP to it over stdio. One code path for the browser, the refs and the audit
//! trail, whichever front end is asking.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Mutex;

use serde_json::{json, Value};

pub struct Mcp {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: i64,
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
        let mut child = Command::new(binary)
            .env("PATH", super::deps::search_path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = BufReader::new(child.stdout.take().expect("piped stdout"));
        let mut mcp = Self { child, stdin, stdout, next_id: 1 };
        mcp.rpc(
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "bigcommerce-manager-app", "version": "0.1.0" }
            }),
        )?;
        mcp.notify("notifications/initialized", json!({}))?;
        Ok(mcp)
    }

    fn send(&mut self, obj: Value) -> std::io::Result<()> {
        writeln!(self.stdin, "{obj}")?;
        self.stdin.flush()
    }

    fn notify(&mut self, method: &str, params: Value) -> std::io::Result<()> {
        self.send(json!({ "jsonrpc": "2.0", "method": method, "params": params }))
    }

    pub fn rpc(&mut self, method: &str, params: Value) -> std::io::Result<Value> {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        loop {
            let mut line = String::new();
            if self.stdout.read_line(&mut line)? == 0 {
                return Err(std::io::Error::other("the manager exited"));
            }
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

    /// Call one tool and return its text, or its error text. Tool errors are
    /// content, not transport failures, so they come back as an Err string the
    /// agent can read.
    pub fn call(&mut self, name: &str, args: Value) -> Result<String, String> {
        let result = self
            .rpc("tools/call", json!({ "name": name, "arguments": args }))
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
        if guard.is_none() {
            let mcp = Mcp::start(&self.binary).map_err(|e| e.to_string())?;
            *guard = Some(mcp);
        }
        Ok(f(guard.as_mut().expect("just started")))
    }

    /// Replace the process, for a restart button or after a crash.
    pub fn restart(&self) -> Result<(), String> {
        let mut guard = self.client.lock().map_err(|e| e.to_string())?;
        if let Some(mut mcp) = guard.take() {
            let _ = mcp.rpc("tools/call", json!({ "name": "bc_session", "arguments": { "action": "stop" } }));
            let _ = mcp.child.kill();
        }
        let mcp = Mcp::start(&self.binary).map_err(|e| e.to_string())?;
        *guard = Some(mcp);
        Ok(())
    }
}

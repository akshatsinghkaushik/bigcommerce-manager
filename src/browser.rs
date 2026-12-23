//! Owns a headless Chrome and speaks the DevTools Protocol to it.
//!
//! The browser is launched from a persistent profile, so a human signs in once
//! and every later run reuses that session. Nothing here stores a password or a
//! token: the profile is an ordinary Chrome profile, the same way your desktop
//! browser keeps you signed in.
//!
//! The control panel renders each section inside a same-origin iframe, so DOM
//! reads go through the injected probe (see probe.js) rather than a selector
//! engine, and clicks are real input events dispatched at the element's
//! on-screen position.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde_json::{Value, json};
use tungstenite::{Message, WebSocket, stream::MaybeTlsStream};

use crate::error::{AppError, Result};
use crate::probe;

const VIEWPORT: (u32, u32) = (1440, 900);

pub struct Browser {
    child: Option<Child>,
    ws: WebSocket<MaybeTlsStream<std::net::TcpStream>>,
    session: String,
    next_id: u64,
    pub profile: PathBuf,
    headless: bool,
    target: String,
    owns_target: bool,
    screencast: Option<Screencast>,
    net_open: std::collections::HashMap<String, OpenCall>,
    net_status: std::collections::HashMap<String, u16>,
    net_done: Vec<NetCall>,
}

/// One request worth keeping: the operation's own call, not the page's assets.
#[derive(Clone, Debug)]
pub struct NetCall {
    pub method: String,
    pub path: String,
    pub status: u16,
    pub ms: u64,
    pub kind: String,
}

struct OpenCall {
    method: String,
    path: String,
    kind: String,
    started: Instant,
}

struct Screencast {
    dir: PathBuf,
    index: u64,
}

impl Browser {
    /// Attach to the Chrome already running on this profile, or start one.
    ///
    /// A second process on the same profile would be forwarded to the first by
    /// Chrome, so the CLI joins the running browser instead of fighting it.
    pub fn open(profile: &Path, headless: bool) -> Result<Self> {
        if let Some((port, path)) = live_devtools(profile) {
            match Self::connect(port, path, profile, headless, None) {
                Ok(browser) => return Ok(browser),
                // A socket that accepts but never answers is a dead Chrome that
                // still owns the profile: clear it and start clean.
                Err(_) => {
                    stop_profile_browsers(profile);
                }
            }
        }
        let exe = chrome_executable()?;
        if let Some(dir) = profile.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::create_dir_all(profile)?;
        let _ = std::fs::remove_file(profile.join("DevToolsActivePort"));
        let mut cmd = Command::new(exe);
        cmd.arg(format!("--user-data-dir={}", profile.display()))
            .arg("--remote-debugging-port=0")
            .arg("--no-first-run")
            .arg("--no-default-browser-check")
            .arg("--disable-background-networking")
            .arg("--disable-features=Translate,MediaRouter")
            .arg(format!("--window-size={},{}", VIEWPORT.0, VIEWPORT.1))
            .arg("about:blank")
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if headless {
            cmd.arg("--headless=new").arg("--hide-scrollbars");
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| AppError::new("chrome_missing", format!("could not start Chrome: {e}")))?;
        let (port, path) = match wait_for_devtools(profile, Duration::from_secs(25)) {
            Ok(v) => v,
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(err);
            }
        };
        Self::connect(port, path, profile, headless, Some(child))
    }

    fn connect(
        port: u16,
        path: String,
        profile: &Path,
        headless: bool,
        mut child: Option<Child>,
    ) -> Result<Self> {
        // Any failure after spawning Chrome must stop the process we started,
        // or it keeps the profile and a later launch is forwarded to it.
        let outcome = Self::connect_inner(port, path, profile, headless, &mut child);
        if outcome.is_err()
            && let Some(c) = child.as_mut()
        {
            let _ = c.kill();
            let _ = c.wait();
        }
        outcome
    }

    fn connect_inner(
        port: u16,
        path: String,
        profile: &Path,
        headless: bool,
        child: &mut Option<Child>,
    ) -> Result<Self> {
        let url = format!("ws://127.0.0.1:{port}{path}");
        // Open the socket and bound the handshake too, so a hung Chrome that
        // accepts TCP but never answers cannot hang the manager.
        let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
        let stream = std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(5))
            .map_err(|e| AppError::new("browser_connect", format!("could not connect to Chrome: {e}")))?;
        stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
        stream.set_write_timeout(Some(Duration::from_secs(5))).ok();
        let (mut ws, _) = tungstenite::client(url.as_str(), tungstenite::stream::MaybeTlsStream::Plain(stream))
            .map_err(|e| AppError::new("browser_connect", format!("could not attach to Chrome: {e}")))?;
        // A short read timeout is what lets send() pump events while it waits.
        if let tungstenite::stream::MaybeTlsStream::Plain(tcp) = ws.get_mut() {
            tcp.set_read_timeout(Some(Duration::from_millis(20))).ok();
        }

        let mut browser = Self {
            child: None,
            ws,
            session: String::new(),
            next_id: 0,
            profile: profile.to_path_buf(),
            headless,
            target: String::new(),
            owns_target: false,
            screencast: None,
            net_open: std::collections::HashMap::new(),
            net_status: std::collections::HashMap::new(),
            net_done: Vec::new(),
        };

        // Reuse the page the browser already has, so a second CLI call does not
        // leave a trail of tabs. A page another client abandoned can answer
        // attach and then ignore everything, so give it a short leash and fall
        // back to a target of our own.
        if let Some(target_id) = first_page_target(&mut browser)
            && let Some(sid) = attach(&mut browser, &target_id)
            && browser
                .send_within("Page.enable", json!({}), Some(&sid), Duration::from_millis(1500))
                .is_ok()
        {
            browser.session = sid;
            browser.target = target_id;
        }
        if browser.session.is_empty() {
            let created = browser.send("Target.createTarget", json!({ "url": "about:blank" }), None)?;
            let target_id = created.get("targetId").and_then(Value::as_str).unwrap_or("").to_string();
            let sid = attach(&mut browser, &target_id)
                .ok_or_else(|| AppError::new("browser_connect", "Chrome refused to attach to a page"))?;
            browser.session = sid;
            browser.target = target_id;
            browser.owns_target = true;
            browser.send("Page.enable", json!({}), None)?;
        }
        for (method, params) in [
            ("Runtime.enable", json!({})),
            ("Network.enable", json!({})),
            (
                "Emulation.setDeviceMetricsOverride",
                json!({ "width": VIEWPORT.0, "height": VIEWPORT.1, "deviceScaleFactor": 1, "mobile": false }),
            ),
        ] {
            browser.send(method, params, None)?;
        }
        browser.child = child.take();
        Ok(browser)
    }

    pub fn headless(&self) -> bool {
        self.headless
    }

    /* ------------------------------------------------------------- protocol */

    /// Send one command and wait for its reply, handling events on the way.
    pub fn send(&mut self, method: &str, params: Value, session: Option<&str>) -> Result<Value> {
        self.send_within(method, params, session, Duration::from_secs(60))
    }

    fn send_within(
        &mut self,
        method: &str,
        params: Value,
        session: Option<&str>,
        timeout: Duration,
    ) -> Result<Value> {
        self.next_id += 1;
        let id = self.next_id;
        let mut msg = json!({ "id": id, "method": method, "params": params });
        if let Some(s) = session.or(Some(self.session.as_str())).filter(|s| !s.is_empty()) {
            msg["sessionId"] = json!(s);
        }
        self.ws
            .send(Message::Text(msg.to_string().into()))
            .map_err(|e| AppError::new("browser_io", e.to_string()))?;
        let started = Instant::now();
        let trace = std::env::var("BC_TRACE").is_ok();
        let deadline = started + timeout;
        loop {
            let Some(value) = self.read_message(deadline)? else {
                if trace {
                    eprintln!("cdp {method} TIMEOUT after {}ms", started.elapsed().as_millis());
                }
                return Err(AppError::new("browser_timeout", format!("{method} got no reply")));
            };
            if value.get("id").and_then(Value::as_u64) == Some(id) {
                if trace {
                    eprintln!("cdp {method} {}ms", started.elapsed().as_millis());
                }
                if let Some(err) = value.get("error") {
                    let text = err.get("message").and_then(Value::as_str).unwrap_or("CDP error");
                    return Err(AppError::new("cdp_error", format!("{method}: {text}")));
                }
                return Ok(value.get("result").cloned().unwrap_or(Value::Null));
            }
            self.handle_event(&value);
        }
    }

    /// Read one message, with a short timeout so callers can pump and move on.
    fn read_message(&mut self, deadline: Instant) -> Result<Option<Value>> {
        loop {
            match self.ws.read() {
                Ok(Message::Text(text)) => {
                    return Ok(serde_json::from_str(&text).ok());
                }
                Ok(Message::Binary(bytes)) => {
                    return Ok(serde_json::from_slice(&bytes).ok());
                }
                Ok(Message::Close(_)) => {
                    return Err(AppError::new("browser_closed", "the browser closed the connection"));
                }
                Ok(_) => continue,
                Err(tungstenite::Error::Io(err))
                    if err.kind() == std::io::ErrorKind::WouldBlock
                        || err.kind() == std::io::ErrorKind::TimedOut
                        || err.kind() == std::io::ErrorKind::Interrupted =>
                {
                    if Instant::now() >= deadline {
                        return Ok(None);
                    }
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                }
                // Any other I/O error means the socket is dead (reset, broken
                // pipe, EOF): report it at once rather than waiting out the
                // caller's deadline.
                Err(tungstenite::Error::Io(err)) => {
                    return Err(AppError::new("browser_closed", format!("Chrome went away: {err}")));
                }
                Err(tungstenite::Error::ConnectionClosed) | Err(tungstenite::Error::AlreadyClosed) => {
                    return Err(AppError::new("browser_closed", "the browser connection closed"));
                }
                Err(tungstenite::Error::Protocol(err)) => {
                    return Err(AppError::new("browser_closed", format!("WebSocket protocol error: {err}")));
                }
                // Other terminal errors cannot recover on the same connection.
                Err(err @ (tungstenite::Error::Utf8(_)
                | tungstenite::Error::Url(_)
                | tungstenite::Error::Http(_)
                | tungstenite::Error::AttackAttempt)) => {
                    return Err(AppError::new("browser_closed", format!("the browser connection failed: {err}")));
                }
                Err(_) => {
                    if Instant::now() >= deadline {
                        return Ok(None);
                    }
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                }
            }
        }
    }

    /// Collect events that arrived on their own, for up to `ms`.
    pub fn pump(&mut self, ms: u64) {
        let deadline = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < deadline {
            match self.read_message(deadline) {
                Ok(Some(value)) => self.handle_event(&value),
                Ok(None) => break,
                Err(_) => break,
            }
        }
    }

    fn handle_event(&mut self, value: &Value) {
        let method = value.get("method").and_then(Value::as_str).unwrap_or("");
        if method.starts_with("Network.") {
            self.handle_network(value, method);
            return;
        }
        if method != "Page.screencastFrame" {
            return;
        }
        let Some(params) = value.get("params") else { return };
        let Some(frame_session) = params.get("sessionId").and_then(Value::as_u64) else { return };
        // Write the frame, then release the next one: Chrome pauses the stream
        // until every frame is acknowledged.
        if let Some(cast) = self.screencast.as_mut()
            && let Some(data) = params.get("data").and_then(Value::as_str) {
                cast.index += 1;
                let name = format!("{:05}.jpg", cast.index);
                if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(data) {
                    let file = cast.dir.join(&name);
                    if std::fs::write(&file, bytes).is_ok() {
                        let line = json!({ "file": format!("frames/{name}"), "ts": now_ms() });
                        let _ = std::fs::OpenOptions::new()
                            .create(true)
                            .append(true)
                            .open(cast.dir.join("..").join("frames.jsonl"))
                            .and_then(|mut f| {
                                use std::io::Write as _;
                                writeln!(f, "{line}")
                            });
                    }
                }
            }
        // Write the ack straight out. Going through send() would read again from
        // inside the caller's read loop and swallow the reply it is waiting for.
        self.next_id += 1;
        let ack = json!({
            "id": self.next_id,
            "method": "Page.screencastFrameAck",
            "params": { "sessionId": frame_session },
            "sessionId": self.session,
        });
        let _ = self.ws.send(Message::Text(ack.to_string().into()));
    }

    fn handle_network(&mut self, value: &Value, method: &str) {
        let Some(params) = value.get("params") else { return };
        let Some(id) = params.get("requestId").and_then(Value::as_str) else { return };
        match method {
            "Network.requestWillBeSent" => {
                let request = params.get("request").cloned().unwrap_or(Value::Null);
                let kind = params.get("type").and_then(Value::as_str).unwrap_or("Other").to_string();
                let path = path_of(request.get("url").and_then(Value::as_str).unwrap_or(""));
                if !relevant(&kind, &path) {
                    return;
                }
                self.net_open.insert(
                    id.to_string(),
                    OpenCall {
                        method: request.get("method").and_then(Value::as_str).unwrap_or("GET").to_string(),
                        path,
                        kind,
                        started: Instant::now(),
                    },
                );
            }
            "Network.responseReceived" => {
                if !self.net_open.contains_key(id) {
                    return;
                }
                let status = params
                    .pointer("/response/status")
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as u16;
                self.net_status.insert(id.to_string(), status);
            }
            "Network.loadingFinished" => {
                let Some(call) = self.net_open.remove(id) else {
                    self.net_status.remove(id);
                    return;
                };
                let status = self.net_status.remove(id).unwrap_or(0);
                self.net_done.push(NetCall {
                    method: call.method,
                    path: call.path,
                    status,
                    ms: call.started.elapsed().as_millis() as u64,
                    kind: call.kind,
                });
            }
            "Network.loadingFailed" => {
                let Some(call) = self.net_open.remove(id) else {
                    self.net_status.remove(id);
                    return;
                };
                self.net_status.remove(id);
                self.net_done.push(NetCall {
                    method: call.method,
                    path: call.path,
                    status: 0,
                    ms: call.started.elapsed().as_millis() as u64,
                    kind: call.kind,
                });
            }
            _ => {}
        }
    }

    /// The calls this operation caused, since the last take.
    pub fn take_network(&mut self) -> Vec<NetCall> {
        // Let the tail of the previous action land before handing it over.
        self.pump(150);
        let mut seen = std::collections::HashSet::new();
        let calls = std::mem::take(&mut self.net_done);
        // The same call repeated in one action is one line.
        calls
            .into_iter()
            .filter(|c| seen.insert(format!("{} {} {}", c.method, c.path, c.status)))
            .collect()
    }

    /* --------------------------------------------------------------- actions */

    /// Run one probe op in the page and unwrap its envelope.
    pub fn op(&mut self, name: &str, args: Value) -> Result<Value> {
        let expression = probe::call(name, &args);
        let result = self.send(
            "Runtime.evaluate",
            json!({ "expression": expression, "returnByValue": true, "awaitPromise": true }),
            None,
        )?;
        if let Some(exception) = result.pointer("/exceptionDetails/message").and_then(Value::as_str) {
            return Err(AppError::new("page_error", exception.to_string()));
        }
        let mut value = result.pointer("/result/value").cloned().unwrap_or(Value::Null);
        if let Some(s) = value.as_str() {
            value = serde_json::from_str(s).map_err(|_| {
                AppError::new("bad_output", format!("probe {name} did not return JSON: {}", truncate(s, 200)))
            })?;
        }
        if value.get("ok").and_then(Value::as_bool) == Some(false) {
            return Err(AppError::new(
                "page_error",
                value.get("error").and_then(Value::as_str).unwrap_or("probe failed").to_string(),
            ));
        }
        Ok(value.get("data").cloned().unwrap_or(Value::Null))
    }

    pub fn scan(&mut self, max: u32, limit: u32, text: bool) -> Result<Value> {
        self.op("scan", json!({ "max": max, "limit": limit, "text": if text { "1" } else { "0" } }))
    }

    pub fn sig(&mut self) -> Result<Value> {
        self.op("sig", json!({}))
    }

    pub fn goto(&mut self, url: &str) -> Result<()> {
        let mut result = match self.send("Page.navigate", json!({ "url": url }), None) {
            Ok(v) => v,
            Err(err) => {
                // A second navigation can cancel the first; one retry settles it.
                if !err.message.contains("cancel") && !err.message.contains("Cannot navigate") {
                    return Err(err);
                }
                sleep(300);
                self.send("Page.navigate", json!({ "url": url }), None)?
            }
        };
        check_navigation(&result, url)?;
        // Page.navigate can also succeed with an errorText (DNS failure,
        // refused connection). Retry once if that error is a cancellation.
        if let Some(err) = result.get("errorText").and_then(Value::as_str)
            && !err.is_empty()
            && (err.contains("ABORTED") || err.contains("cancel"))
        {
            sleep(300);
            result = self.send("Page.navigate", json!({ "url": url }), None)?;
            check_navigation(&result, url)?;
        }
        // settle() alone returns at once on the old page: about:blank is already
        // "complete", so wait for the new document before judging it ready.
        // Wait for the requested path, not just the host: every control panel
        // URL shares one host, so a host check returns on the page we left.
        let want = url.split(['?', '#']).next().unwrap_or(url).to_string();
        // A probe sweep visits pages that will refuse; waiting the full timeout
        // on each one is most of the cost. BC_FAST shortens the patience.
        let fast = std::env::var("BC_FAST").is_ok();
        let deadline = Instant::now() + Duration::from_secs(if fast { 6 } else { 20 });
        let mut seen = String::new();
        let mut since = Instant::now();
        while Instant::now() < deadline {
            if let Ok(sig) = self.sig() {
                let current = sig.get("urls").and_then(Value::as_str).unwrap_or("");
                let top = current.split('|').next().unwrap_or("");
                let here = top.split(['?', '#']).next().unwrap_or(top);
                if here == want || here.starts_with(&want) || top.starts_with("https://login.") {
                    break;
                }
                // A redirect that lands somewhere else is still a landing: once
                // a real URL has held still, stop waiting for the one we asked
                // for rather than burning the whole timeout.
                if !top.starts_with("about:") && !top.is_empty() && top != seen {
                    seen = top.to_string();
                    since = Instant::now();
                } else if !seen.is_empty() && since.elapsed() > Duration::from_millis(1200) {
                    break;
                }
            }
            self.pump(100);
            sleep(100);
        }
        sleep(120);
        self.settle(if std::env::var("BC_FAST").is_ok() { 3000 } else { 10_000 });
        Ok(())
    }

    pub fn click_point(&mut self, x: i64, y: i64) -> Result<()> {
        let event = |kind: &str, button: &str, count: u32| {
            json!({ "type": kind, "x": x, "y": y, "button": button,
                    "buttons": if kind == "mousePressed" { 1 } else { 0 },
                    "clickCount": count })
        };
        for (kind, button, count) in [("mouseMoved", "none", 0), ("mousePressed", "left", 1), ("mouseReleased", "left", 1)] {
            self.send("Input.dispatchMouseEvent", event(kind, button, count), None)?;
        }
        Ok(())
    }

    /// Put a file on a file input. The page cannot do this itself, so the
    /// element comes back as a remote object and the protocol sets the files.
    pub fn set_file(&mut self, target: Value, path: &str) -> Result<()> {
        let mut expression = String::from("(() => { ");
        expression.push_str(probe::LIB);
        expression.push_str("; return __bc.node(");
        expression.push_str(&target.to_string());
        expression.push_str("); })()");
        let result = self.send(
            "Runtime.evaluate",
            json!({ "expression": expression, "returnByValue": false, "awaitPromise": true }),
            None,
        )?;
        let object_id = result
            .pointer("/result/objectId")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::new("not_found", "no file input matched"))?;
        self.send(
            "DOM.setFileInputFiles",
            json!({ "files": [path], "objectId": object_id }),
            None,
        )?;
        self.settle(8000);
        Ok(())
    }

    pub fn insert_text(&mut self, text: &str) -> Result<()> {
        self.send("Input.insertText", json!({ "text": text }), None)?;
        Ok(())
    }

    pub fn key(&mut self, combo: &str) -> Result<()> {
        let (key, code, modifiers, vk_code) = key_descriptor(combo)?;
        for kind in ["keyDown", "keyUp"] {
            let mut params = json!({ "type": kind, "key": key, "code": code, "modifiers": modifiers,
                    "windowsVirtualKeyCode": vk_code });
            // Blink only dispatches keypress (what submits a form) when the
            // keydown carries text, so Enter needs "\r" as a real keyboard does.
            if kind == "keyDown" && key == "Enter" && modifiers & (1 | 2 | 4) == 0 {
                params["text"] = json!("\r");
            }
            self.send("Input.dispatchKeyEvent", params, None)?;
        }
        Ok(())
    }

    /// A JPEG straight from the renderer, for pages that go into a document.
    pub fn screenshot_jpeg(&mut self, file: &Path, quality: u8) -> Result<()> {
        let result = self.send(
            "Page.captureScreenshot",
            json!({ "format": "jpeg", "quality": quality }),
            None,
        )?;
        let data = result.get("data").and_then(Value::as_str).unwrap_or("");
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data)
            .map_err(|e| AppError::new("bad_output", e.to_string()))?;
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(file, bytes)?;
        Ok(())
    }

    pub fn screenshot(&mut self, file: &Path) -> Result<()> {
        let result = self.send("Page.captureScreenshot", json!({ "format": "png" }), None)?;
        let data = result.get("data").and_then(Value::as_str).unwrap_or("");
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data)
            .map_err(|e| AppError::new("bad_output", e.to_string()))?;
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(file, bytes)?;
        Ok(())
    }

    pub fn start_screencast(&mut self, dir: &Path) -> Result<()> {
        std::fs::create_dir_all(dir)?;
        // A second process joining the run continues the numbering instead of
        // overwriting frames already in the folder.
        let index = std::fs::read_dir(dir)
            .map(|entries| {
                entries
                    .filter_map(|e| e.ok())
                    .filter_map(|e| {
                        let name = e.file_name().to_string_lossy().to_string();
                        name.strip_suffix(".jpg").and_then(|stem| stem.parse::<u64>().ok())
                    })
                    .max()
                    .unwrap_or(0)
            })
            .unwrap_or(0);
        self.screencast = Some(Screencast { dir: dir.to_path_buf(), index });
        self.send(
            "Page.startScreencast",
            json!({ "format": "jpeg", "quality": 70, "maxWidth": VIEWPORT.0, "maxHeight": VIEWPORT.1, "everyNthFrame": 1 }),
            None,
        )?;
        Ok(())
    }

    /// Wait until the shell and the content frame have both finished loading
    /// and the DOM has stopped changing.
    pub fn settle(&mut self, timeout_ms: u64) -> bool {
        let started = Instant::now();
        let mut last = String::new();
        let mut stable = 0;
        while started.elapsed() < Duration::from_millis(timeout_ms) {
            let Ok(s) = self.sig() else {
                sleep(150);
                continue;
            };
            let key = format!(
                "{}|{}|{}",
                s.get("urls").and_then(Value::as_str).unwrap_or(""),
                s.get("n").and_then(Value::as_u64).unwrap_or(0),
                s.get("len").and_then(Value::as_u64).unwrap_or(0)
            );
            let ready = s.get("ready").and_then(Value::as_bool).unwrap_or(false)
                && s.get("pending").and_then(Value::as_bool) != Some(true);
            if ready && key == last {
                stable += 1;
            } else {
                stable = 0;
            }
            // Three quiet samples: Angular and React screens mount in bursts,
            // and two samples let a half-rendered form look settled.
            if stable >= 3 {
                self.pump(60);
                return true;
            }
            last = key;
            self.pump(120);
            sleep(80);
        }
        false
    }

    /// Leave the browser running after this process exits: the sign-in window
    /// has to outlive the CLI call that opened it.
    pub fn detach(&mut self) {
        self.child = None;
    }


    pub fn shutdown(&mut self) {
        let _ = self.send("Page.stopScreencast", json!({}), None);
        if self.owns_target && !self.target.is_empty() {
            let _ = self.send("Target.closeTarget", json!({ "targetId": self.target }), None);
        }
        let _ = self.ws.close(None);
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        if self.owns_target && !self.target.is_empty() {
            let _ = self.send("Target.closeTarget", json!({ "targetId": self.target.clone() }), None);
        }
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/* ------------------------------------------------------------------ helpers */

pub fn chrome_executable() -> Result<PathBuf> {
    if let Ok(path) = std::env::var("BC_CHROME") {
        return Ok(PathBuf::from(path));
    }
    let candidates = [
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
        "/usr/bin/google-chrome",
        "/usr/bin/chromium",
        "/usr/bin/chromium-browser",
    ];
    for c in candidates {
        if Path::new(c).exists() {
            return Ok(PathBuf::from(c));
        }
    }
    if cfg!(target_os = "windows") {
        let roots = ["ProgramFiles", "ProgramFiles(x86)", "LocalAppData"];
        for root in roots {
            if let Ok(base) = std::env::var(root) {
                let candidate = PathBuf::from(base).join("Google/Chrome/Application/chrome.exe");
                if candidate.exists() {
                    return Ok(candidate);
                }
            }
        }
    }
    let finder = if cfg!(target_os = "windows") { "where" } else { "which" };
    for name in ["google-chrome", "chromium", "chrome"] {
        if let Ok(out) = Command::new(finder).arg(name).output()
            && out.status.success() {
                let path = String::from_utf8_lossy(&out.stdout).lines().next().unwrap_or("").trim().to_string();
                if !path.is_empty() {
                    return Ok(PathBuf::from(path));
                }
            }
    }
    Err(AppError::new(
        "chrome_missing",
        "no Chrome found. Install Google Chrome or set BC_CHROME to the executable.",
    ))
}

/// Stop every Chrome running on this profile, so a fresh launch owns it.
pub fn stop_profile_browsers(profile: &Path) -> usize {
    if cfg!(target_os = "windows") {
        return stop_profile_browsers_windows(profile);
    }
    // No leading dashes in the pattern: pkill would read them as options. The
    // path is escaped and anchored at an argument boundary, so /profile does
    // not also match /profile-staging.
    let escaped = escape_regex(&profile.display().to_string());
    let pattern = format!("user-data-dir=\"?{escaped}\"?( |$)");
    let out = Command::new("pkill").arg("-f").arg(&pattern).output();
    let killed = out.map(|o| o.status.success()).unwrap_or(false) as usize;
    let _ = std::fs::remove_file(profile.join("DevToolsActivePort"));
    // Chrome needs a moment to unwind before the profile is usable again.
    if killed > 0 {
        sleep(600);
    }
    killed
}

fn attach(browser: &mut Browser, target_id: &str) -> Option<String> {
    let attached = browser
        .send("Target.attachToTarget", json!({ "targetId": target_id, "flatten": true }), None)
        .ok()?;
    let sid = attached.get("sessionId").and_then(Value::as_str).unwrap_or("").to_string();
    (!sid.is_empty()).then_some(sid)
}

/// The first real page in the browser, if it has one.
fn first_page_target(browser: &mut Browser) -> Option<String> {
    let targets = browser.send("Target.getTargets", json!({}), None).ok()?;
    let list = targets.get("targetInfos").and_then(Value::as_array)?;
    let pages: Vec<&Value> = list
        .iter()
        .filter(|t| t.get("type").and_then(Value::as_str) == Some("page"))
        .collect();
    // Prefer a page already on the store, then anything that is not a blank tab.
    let preferred = pages
        .iter()
        .find(|t| t.get("url").and_then(Value::as_str).unwrap_or("").contains("mybigcommerce.com"))
        .or_else(|| pages.iter().find(|t| t.get("url").and_then(Value::as_str).unwrap_or("") != "about:blank"))
        .or_else(|| pages.first())?;
    preferred.get("targetId").and_then(Value::as_str).map(str::to_string)
}

/// A Chrome already listening on this profile, if there is one.
fn live_devtools(profile: &Path) -> Option<(u16, String)> {
    let raw = std::fs::read_to_string(profile.join("DevToolsActivePort")).ok()?;
    let mut lines = raw.lines();
    let port = lines.next()?.trim().parse::<u16>().ok()?;
    let path = lines.next()?.trim().to_string();
    if !path.starts_with("/devtools/") {
        return None;
    }
    // The file outlives a crash: only trust it if something answers.
    std::net::TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        Duration::from_millis(400),
    )
    .ok()?;
    Some((port, path))
}

/// Chrome writes the chosen port and browser path here once it is listening.
fn wait_for_devtools(profile: &Path, timeout: Duration) -> Result<(u16, String)> {
    let file = profile.join("DevToolsActivePort");
    let started = Instant::now();
    while started.elapsed() < timeout {
        if let Ok(raw) = std::fs::read_to_string(&file) {
            let mut lines = raw.lines();
            if let (Some(port), Some(path)) = (lines.next(), lines.next())
                && let Ok(port) = port.trim().parse::<u16>()
                    && path.starts_with("/devtools/") {
                        return Ok((port, path.trim().to_string()));
                    }
        }
        sleep(100);
    }
    Err(AppError::new(
        "browser_launch",
        format!("Chrome did not open a debugging port ({})", file.display()),
    ))
}

fn key_descriptor(combo: &str) -> Result<(String, String, u32, u32)> {
    let mut modifiers = 0;
    let mut key = combo.trim();
    for _ in 0..4 {
        if let Some(rest) = key.strip_prefix("Meta+") {
            modifiers |= 4;
            key = rest;
        } else if let Some(rest) = key.strip_prefix("Ctrl+") {
            modifiers |= 2;
            key = rest;
        } else if let Some(rest) = key.strip_prefix("Alt+") {
            modifiers |= 1;
            key = rest;
        } else if let Some(rest) = key.strip_prefix("Shift+") {
            modifiers |= 8;
            key = rest;
        } else {
            break;
        }
    }
    if key.is_empty() {
        return Err(AppError::new("bad_request", format!("no key in \"{combo}\"")));
    }
    let (code, vk_code) = key_spec(key).ok_or_else(|| {
        AppError::new(
            "bad_request",
            format!("unsupported key \"{key}\": use a letter, digit, punctuation, Enter, Escape, Tab, Backspace, Delete, Space, Home, End, PageUp, PageDown, an arrow key or F1-F12"),
        )
    })?;
    Ok((key.to_string(), code, modifiers, vk_code))
}

/// The CDP code name and virtual key code for one key name. Unknown names are
/// refused instead of guessed, so "Delete" is not sent as the letter D.
fn key_spec(key: &str) -> Option<(String, u32)> {
    const NAMED: &[(&str, &str, u32)] = &[
        ("Enter", "Enter", 13),
        ("Tab", "Tab", 9),
        ("Escape", "Escape", 27),
        ("Backspace", "Backspace", 8),
        ("Delete", "Delete", 46),
        ("Insert", "Insert", 45),
        ("Home", "Home", 36),
        ("End", "End", 35),
        ("PageUp", "PageUp", 33),
        ("PageDown", "PageDown", 34),
        ("ArrowUp", "ArrowUp", 38),
        ("ArrowDown", "ArrowDown", 40),
        ("ArrowLeft", "ArrowLeft", 37),
        ("ArrowRight", "ArrowRight", 39),
        ("Space", "Space", 32),
        (" ", "Space", 32),
        ("F1", "F1", 112),
        ("F2", "F2", 113),
        ("F3", "F3", 114),
        ("F4", "F4", 115),
        ("F5", "F5", 116),
        ("F6", "F6", 117),
        ("F7", "F7", 118),
        ("F8", "F8", 119),
        ("F9", "F9", 120),
        ("F10", "F10", 121),
        ("F11", "F11", 122),
        ("F12", "F12", 123),
        (".", "Period", 190),
        (",", "Comma", 188),
        ("/", "Slash", 191),
        (";", "Semicolon", 186),
        ("'", "Quote", 222),
        ("[", "BracketLeft", 219),
        ("]", "BracketRight", 221),
        ("\\", "Backslash", 220),
        ("-", "Minus", 189),
        ("=", "Equal", 187),
        ("`", "Backquote", 192),
    ];
    if let Some((_, code, vk)) = NAMED.iter().find(|(name, _, _)| *name == key) {
        return Some(((*code).to_string(), *vk));
    }
    let mut chars = key.chars();
    let c = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    if c.is_ascii_alphabetic() {
        let up = c.to_ascii_uppercase();
        return Some((format!("Key{up}"), up as u32));
    }
    if c.is_ascii_digit() {
        return Some((format!("Digit{c}"), c as u32));
    }
    None
}

fn check_navigation(result: &Value, url: &str) -> Result<()> {
    let Some(err) = result.get("errorText").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
        return Ok(());
    };
    // A cancelled navigation (ERR_ABORTED) is expected when the page starts
    // another load; goto() retries it once. Any other errorText is a failure.
    if err.contains("ABORTED") || err.contains("cancel") {
        return Ok(());
    }
    Err(AppError::new("navigation_failed", format!("could not load {url}: {err}")))
}

fn escape_regex(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        if matches!(c, '.' | '+' | '*' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '^' | '$' | '|' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[cfg(target_os = "windows")]
fn stop_profile_browsers_windows(profile: &Path) -> usize {
    // A regex keeps brackets and other wildcard characters in the path literal,
    // and allows the quotes Chrome adds around an argument with spaces.
    let escaped = escape_regex(&profile.display().to_string()).replace('\'', "''");
    let pattern = format!("--user-data-dir=\"?{escaped}\"?(\\s|$)");
    let script = format!(
        "Get-CimInstance Win32_Process | Where-Object {{ $_.CommandLine -match '{pattern}' }} | ForEach-Object {{ Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }}"
    );
    let out = Command::new("powershell").args(["-NoProfile", "-Command", &script]).output();
    let killed = out.map(|o| o.status.success()).unwrap_or(false) as usize;
    let _ = std::fs::remove_file(profile.join("DevToolsActivePort"));
    if killed > 0 {
        sleep(600);
    }
    killed
}

#[cfg(not(target_os = "windows"))]
fn stop_profile_browsers_windows(_profile: &Path) -> usize {
    0
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Origin stripped, query kept only when it is short enough to read.
fn path_of(url: &str) -> String {
    let rest = match url.split("://").nth(1) {
        Some(r) => r,
        None => return url.to_string(),
    };
    match rest.find('/') {
        Some(i) => {
            let path = &rest[i..];
            if path.len() > 120 {
                path.split('?').next().unwrap_or(path).to_string()
            } else {
                path.to_string()
            }
        }
        None => "/".to_string(),
    }
}

/// Keep the operation, drop the render: documents, XHR and fetch on the store
/// itself, minus the shell's own bootstrap and the beacons every page fires.
fn relevant(kind: &str, path: &str) -> bool {
    if !matches!(kind, "XHR" | "Fetch" | "Document") {
        return false;
    }
    if !(path.starts_with("/manage") || path.starts_with("/api") || path.starts_with("/admin")) {
        return false;
    }
    let path_only = path.split('?').next().unwrap_or(path);
    const NOISE_PREFIXES: [&str; 3] = [
        "/remote.php",      // session keep alive
        "/admin/iac/",      // installed apps, polled by the shell
        "/admin/services/", // store metadata the shell wants
    ];
    if NOISE_PREFIXES.iter().any(|p| path_only.starts_with(p)) {
        return false;
    }
    // Match whole path segments, not substrings: "ping" must not drop
    // /manage/settings/shipping, and "track" must not drop tracking pages.
    const NOISE_SEGMENTS: [&str; 9] = [
        "envelope",    // error reporting, one per page action
        "heartbeat",
        "store-token",
        "analytics",
        "telemetry",
        "metrics",
        "track",
        "beacon",
        "ping",
    ];
    let segments: Vec<&str> = path_only.split('/').filter(|s| !s.is_empty()).collect();
    if segments.iter().any(|seg| {
        let lower = seg.to_ascii_lowercase();
        NOISE_SEGMENTS.iter().any(|n| lower == *n || lower.starts_with(&format!("{n}.")))
    }) {
        return false;
    }
    let last = segments.last().copied().unwrap_or("");
    if last.eq_ignore_ascii_case("favicon.ico") || last.eq_ignore_ascii_case("manifest.json") {
        return false;
    }
    true
}

pub fn sleep(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

pub fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        return s.to_string();
    }
    s.chars().take(n).collect::<String>() + "..."
}

/// `/manage/products/add` -> ("products", "add").
pub fn parse_section(url: &str, store: &str) -> (String, String) {
    let host = |u: &str| u.split("://").nth(1).and_then(|r| r.split('/').next()).unwrap_or("").to_string();
    if !url.contains("://") || host(url) != host(store) {
        return (host(url), String::new());
    }
    let path = url.split("://").nth(1).and_then(|r| r.find('/').map(|i| &r[i..])).unwrap_or("/");
    let path = path.split(['?', '#']).next().unwrap_or("/");
    let tail = path.strip_prefix("/manage").unwrap_or(path);
    let mut parts = tail.split('/').filter(|p| !p.is_empty());
    (parts.next().unwrap_or("dashboard").to_string(), parts.collect::<Vec<_>>().join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_come_from_the_shell_path() {
        let store = "https://store-abc.mybigcommerce.com";
        assert_eq!(
            parse_section("https://store-abc.mybigcommerce.com/manage/products/add", store),
            ("products".into(), "add".into())
        );
        assert_eq!(
            parse_section("https://store-abc.mybigcommerce.com/manage/products/import?step=1", store),
            ("products".into(), "import".into())
        );
        assert_eq!(parse_section("https://store-abc.mybigcommerce.com/manage", store).0, "dashboard");
        assert_eq!(parse_section("https://login.bigcommerce.com/x", store).0, "login.bigcommerce.com");
    }

    #[test]
    fn key_combos_split_into_modifiers() {
        assert_eq!(key_descriptor("Meta+a").unwrap(), ("a".into(), "KeyA".into(), 4, 65));
        assert_eq!(key_descriptor("Enter").unwrap(), ("Enter".into(), "Enter".into(), 0, 13));
        assert_eq!(key_descriptor("Shift+Tab").unwrap(), ("Tab".into(), "Tab".into(), 8, 9));
        assert_eq!(key_descriptor("Alt+ArrowLeft").unwrap(), ("ArrowLeft".into(), "ArrowLeft".into(), 1, 37));
    }

    #[test]
    fn unknown_keys_are_refused_and_punctuation_maps_to_its_own_code() {
        assert!(key_descriptor("Bogus").is_err());
        assert!(key_descriptor("").is_err());
        assert_eq!(key_spec("Delete"), Some(("Delete".into(), 46)));
        assert_eq!(key_spec("Home"), Some(("Home".into(), 36)));
        assert_eq!(key_spec("."), Some(("Period".into(), 190)));
        assert_eq!(key_spec("1"), Some(("Digit1".into(), 49)));
    }

    #[test]
    fn network_noise_matches_segments_not_substrings() {
        assert!(relevant("XHR", "/manage/settings/shipping"));
        assert!(relevant("XHR", "/manage/orders/tracking-numbers"));
        assert!(!relevant("XHR", "/manage/ping"));
        assert!(!relevant("XHR", "/admin/ping?x=1"));
        assert!(!relevant("XHR", "/manage/analytics/pageviews"));
        assert!(!relevant("Fetch", "/manage/manifest.json"));
        assert!(!relevant("Fetch", "/remote.php"));
        assert!(!relevant("XHR", "/admin/iac/poll"));
    }

    #[test]
    fn truncation_never_splits_a_character() {
        assert_eq!(truncate("abcdef", 3), "abc...");
        assert_eq!(truncate("abc", 3), "abc");
        assert_eq!(truncate("áéíóú", 2), "áé...");
    }
}

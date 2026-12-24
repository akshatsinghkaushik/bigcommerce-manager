//! The operations, independent of transport: the MCP server and the dev CLI
//! both call these. Each one is audited, and the audit is what makes a run
//! readable afterwards ("it opened Products, clicked Add, filled four fields,
//! saved").

use std::time::Instant;

use serde_json::{Value, json};

use crate::browser::{Browser, parse_section};
use crate::config::{self, Config};
use crate::error::{AppError, Result};
use crate::session::{self, Event, Session, list_sessions};

const NAVMAP: &str = include_str!("../knowledge/navmap.json");
const ACCESS: &str = include_str!("../knowledge/access-control.md");

struct RefItem {
    f: u64,
    p: Value,
    m: Option<String>,
    // Identity of the scanned element, checked again before the ref is used.
    identity: Value,
}

/// The page fingerprint, plus the stable locator and identity of a field.
fn ref_item_from(e: &Value) -> Option<RefItem> {
    Some(RefItem {
        f: e.get("f")?.as_u64()?,
        p: e.get("p").cloned().unwrap_or(Value::Null),
        m: e.get("m").and_then(Value::as_str).map(str::to_string),
        identity: json!({
            "role": e.get("role"),
            "name": e.get("name"),
            "href": e.get("href"),
            "rowText": e.get("rowText"),
        }),
    })
}

fn same_host(a: &str, b: &str) -> bool {
    let host = |u: &str| u.split("://").nth(1).and_then(|r| r.split('/').next()).unwrap_or("").to_lowercase();
    !host(a).is_empty() && host(a) == host(b)
}

#[derive(Default)]
struct Last {
    url: String,
    section: String,
    page: String,
}

pub struct AdminOps {
    cfg: Config,
    browser: Option<Browser>,
    session: Option<Session>,
    refs: Vec<RefItem>,
    // Frame URLs of the page the refs were scanned from; a ref is only valid
    // while the page still has them.
    refs_sig: Option<String>,
    recording: bool,
    last: Last,
}

impl AdminOps {
    pub fn new(cfg: Config) -> Result<Self> {
        if cfg.store_url.is_empty() {
            return Err(config::no_store_error());
        }
        Ok(Self {
            cfg,
            browser: None,
            session: None,
            refs: Vec::new(),
            refs_sig: None,
            recording: false,
            last: Last::default(),
        })
    }

    pub fn store(&self) -> &str {
        &self.cfg.store_url
    }

    pub fn config(&self) -> &Config {
        &self.cfg
    }

    /* ------------------------------------------------------------- plumbing */

    fn browser(&mut self) -> Result<&mut Browser> {
        if self.browser.is_none() {
            if self.cfg.store_url.is_empty() {
                return Err(config::no_store_error());
            }
            let browser = Browser::open(&self.cfg.profile, self.cfg.headless)?;
            self.browser = Some(browser);
        }
        Ok(self.browser.as_mut().expect("browser just set"))
    }

    fn ready(&mut self, resume_last_page: bool) -> Result<()> {
        let fresh_session = self.session.is_none();
        if fresh_session {
            let session = match session::read_pointer().filter(|p| {
                p.dir.exists() && now_ms().saturating_sub(p.started_ms) < self.cfg.session_max_age_ms
            }) {
                Some(pointer) => {
                    let s = Session::attach(pointer.dir)?;
                    let (refs, sig) = s.load_ref_state();
                    self.refs = refs.into_iter().filter_map(|r| ref_item_from(&r)).collect();
                    self.refs_sig = sig;
                    s
                }
                None => {
                    let label = std::env::var("BC_SESSION_LABEL").unwrap_or_else(|_| "run".to_string());
                    let s = Session::create(&label)?;
                    session::write_pointer(&s.dir)?;
                    s
                }
            };
            self.session = Some(session);
            self.recording = false;
        }
        let opened = self.browser.is_none();
        if opened {
            let browser = Browser::open(&self.cfg.profile, self.cfg.headless)?;
            self.browser = Some(browser);
        }
        // Every path that opens or replaces a browser starts (or restarts) the
        // recording for the current run, including a reconnect after a crash
        // and a login status check that created the session before any action.
        if opened || !self.recording {
            self.start_recording()?;
        }
        // A fresh browser (or a new session) opens on about:blank: resume the
        // last page of the configured store instead of reporting an empty tab.
        if resume_last_page && (fresh_session || opened) {
            self.resume_page()?;
        }
        if fresh_session || opened {
            self.touch();
        }
        Ok(())
    }

    fn start_recording(&mut self) -> Result<()> {
        if self.cfg.no_record {
            self.recording = true;
            return Ok(());
        }
        let Some(session) = self.session.as_ref() else { return Ok(()) };
        let dir = session.dir.join("frames");
        if self.browser.is_some() {
            self.browser()?.start_screencast(&dir)?;
            self.recording = true;
        }
        Ok(())
    }

    /// Navigate the current browser to the last page, but only when that page
    /// belongs to the configured store; otherwise open the store's dashboard.
    fn resume_page(&mut self) -> Result<()> {
        let Some(url) = session::load_last_url() else { return Ok(()) };
        let target = if same_host(&url, &self.cfg.store_url) {
            url
        } else {
            format!("{}/manage/dashboard", self.cfg.store_url)
        };
        self.browser()?.goto(&target)
    }

    /// Refresh where we are, cheaply: one page eval, no element walk.
    fn touch(&mut self) {
        let store = self.cfg.store_url.clone();
        let Ok(sig) = self.browser().and_then(|b| b.sig()) else { return };
        let urls = sig.get("urls").and_then(Value::as_str).unwrap_or("");
        let url = urls.split('|').next().unwrap_or("").to_string();
        let (section, page) = parse_section(&url, &store);
        if !url.is_empty() {
            session::save_last_url(&url);
        }
        self.last = Last { url, section, page };
    }

    fn where_am_i(&self) -> String {
        [self.last.section.as_str(), self.last.page.as_str()]
            .iter()
            .filter(|s| !s.is_empty())
            .cloned()
            .collect::<Vec<_>>()
            .join(" / ")
    }

    fn shot(&mut self, label: &str) -> Result<Option<String>> {
        let Some(session) = self.session.as_mut() else { return Ok(None) };
        let seq = session.next_seq()?;
        let name = format!("{:03}-{}.png", seq, session::slugify(label));
        let file = self.session.as_ref().expect("session just checked").dir.join("steps").join(&name);
        let Some(browser) = self.browser().ok() else { return Ok(None) };
        if browser.screenshot(&file).is_err() {
            return Ok(None);
        }
        Ok(Some(format!("steps/{name}")))
    }

    fn trace(
        &mut self,
        tool: &str,
        args: Value,
        label: String,
        mut f: impl FnMut(&mut Self) -> Result<Value>,
    ) -> Result<Value> {
        self.ready(!matches!(tool, "goto"))?;
        // Drop whatever the previous action left behind, so this step's calls
        // are its own.
        if let Ok(browser) = self.browser() {
            browser.take_network();
        }
        // Know which page the action starts from, for undo recipes and for the
        // audit line: an action that navigates must record the page it left.
        self.touch();
        let page_before = self.last.url.clone();
        let started = Instant::now();
        // Reserve the action number before a mutating callback runs, so a
        // failed reservation cannot leave a changed page with no audit entry.
        if is_mutating(tool)
            && let Some(session) = self.session.as_mut()
        {
            session.next_seq()?;
        }
        let mut outcome = f(self);
        // A long sweep can outlive its browser. Start a clean one rather than
        // recording a crash as a missing feature. Only read-only steps are
        // retried: repeating a write after a lost reply could save or delete
        // twice, so a write reports that its outcome is unknown instead.
        if let Err(err) = &outcome
            && matches!(err.code.as_str(), "browser_closed" | "browser_timeout" | "browser_io")
        {
            self.browser = None;
            let reconnected = self.ready(!matches!(tool, "goto")).is_ok();
            if reconnected && !is_mutating(tool) {
                outcome = f(self);
            } else {
                outcome = Err(AppError::new(
                    "browser_unknown",
                    format!("the browser disconnected during {tool}; the outcome is unknown. Check the page before trying again ({err})"),
                ));
            }
        }
        // Give the renderer a beat to paint the settled page: screencast frames
        // only exist when something was painted, and the result is the frame
        // that matters.
        if let Ok(browser) = self.browser() {
            browser.pump(400);
        }
        self.touch();
        let network = self.browser().map(|b| b.take_network()).unwrap_or_default();
        let calls: Vec<Value> = network
            .iter()
            .map(|c| json!({ "method": c.method, "path": c.path, "status": c.status, "ms": c.ms, "kind": c.kind }))
            .collect();
        let out_network = Value::Array(calls.clone());
        let mut out = match outcome {
            Ok(v) => v,
            Err(err) => {
                // Never mask the action's own error with a screenshot failure.
                let shot = if is_mutating(tool) { self.shot(&label).unwrap_or(None) } else { None };
                if let Err(write) = self.record(tool, args, label, started, false, None, Some(err.to_string()), shot, calls, None, None) {
                    return Err(AppError::new(
                        "audit_write_failed",
                        format!("{}; the audit line could not be written: {}", err.message, write.message),
                    ));
                }
                return Err(err);
            }
        };
        let (mut undo, reverts, summary) = out
            .as_object_mut()
            .map(|obj| {
                let summary = obj.remove("__summary").and_then(|v| v.as_str().map(str::to_string));
                let undo = obj.remove("__undo");
                let reverts = obj.remove("__reverts").and_then(|v| v.as_u64());
                (undo, reverts, summary)
            })
            .unwrap_or((None, None, None));
        // Record the page the action started on: after the action `touch()`
        // sees the destination, which is not where the field lives.
        if let Some(obj) = undo.as_mut().and_then(Value::as_object_mut) {
            obj.entry("page".to_string()).or_insert_with(|| json!(page_before));
        }
        let shot = if is_mutating(tool) { self.shot(&label)? } else { None };
        self.record(tool, args, label, started, true, summary, None, shot, calls, undo, reverts)?;
        if let Some(obj) = out.as_object_mut() {
            obj.insert("network".into(), json!(out_network));
        }
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    fn record(
        &mut self,
        tool: &str,
        args: Value,
        label: String,
        started: Instant,
        ok: bool,
        summary: Option<String>,
        error: Option<String>,
        shot: Option<String>,
        network: Vec<Value>,
        undo: Option<Value>,
        reverts: Option<u64>,
    ) -> Result<()> {
        let section = self.where_am_i();
        let url = self.last.url.clone();
        let Some(session) = self.session.as_mut() else { return Ok(()) };
        session.event(
            Event {
                tool: tool.to_string(),
                args,
                ok,
                ms: started.elapsed().as_millis() as u64,
                label,
                section,
                url,
                summary,
                error,
                network,
                undo,
                reverts,
            },
            shot,
        )
    }

    /* ---------------------------------------------------------------- read */

    pub fn status(&mut self) -> Result<Value> {
        self.trace("status", json!({}), "status".into(), |ops| {
            let scan = ops.browser()?.scan(1, 0, false)?;
            let url = scan.get("url").and_then(Value::as_str).unwrap_or("").to_string();
            let (section, page) = parse_section(&url, &ops.cfg.store_url);
            ops.last = Last { url: url.clone(), section: section.clone(), page: page.clone() };
            let store = ops.cfg.store_url.clone();
            let browser = ops.browser()?;
            Ok(json!({
                "store": store,
                "profile": browser.profile.to_string_lossy(),
                "headless": browser.headless(),
                "url": url,
                "section": section,
                "page": page,
                "title": scan.get("title").cloned().unwrap_or(Value::Null),
                "frames": scan.get("frames").cloned().unwrap_or(Value::Null),
                "session": ops.session.as_ref().map(Session::info),
            }))
        })
    }

    /// Is the persistent profile actually signed in to the store?
    ///
    /// A signed-out store answers the dashboard URL with a login page, so the
    /// test is: the dashboard loaded, the shell mounted its content frame, and
    /// that frame has text in it.
    pub fn signed_in(&mut self, fresh_nav: bool) -> Result<(bool, Value)> {
        if fresh_nav {
            let url = format!("{}/manage/dashboard", self.cfg.store_url);
            self.browser()?.goto(&url)?;
        }
        let scan = self.browser()?.scan(1, 600, true)?;
        let url = scan.get("url").and_then(Value::as_str).unwrap_or("").to_string();
        let section = parse_section(&url, &self.cfg.store_url).0;
        let frames = scan.get("frames").and_then(Value::as_array).cloned().unwrap_or_default();
        let text = scan.get("text").and_then(Value::as_str).unwrap_or("");
        let signed = section == "dashboard" && frames.len() > 1 && text.len() > 40;
        Ok((
            signed,
            json!({ "url": url, "section": section, "frames": frames.len(), "textLength": text.len() }),
        ))
    }

    /// Record a session without starting or touching the browser, for
    /// operations (login) that manage the browser themselves.
    fn audit_session(&mut self) -> bool {
        if self.session.is_some() {
            return true;
        }
        let made = match session::read_pointer().filter(|p| {
            p.dir.exists() && now_ms().saturating_sub(p.started_ms) < self.cfg.session_max_age_ms
        }) {
            Some(pointer) => Session::attach(pointer.dir).ok(),
            None => {
                let label = std::env::var("BC_SESSION_LABEL").unwrap_or_else(|_| "run".to_string());
                Session::create(&label).ok().map(|s| {
                    let _ = session::write_pointer(&s.dir);
                    s
                })
            }
        };
        if let Some(s) = made {
            self.session = Some(s);
            true
        } else {
            false
        }
    }

    pub fn login(&mut self, action: &str) -> Result<Value> {
        let started = Instant::now();
        let outcome = self.login_action(action);
        self.audit_session();
        let label = format!("login {action}");
        let args = json!({ "action": action });
        match outcome {
            Ok(v) => {
                if let Some(url) = v.pointer("/detail/url").and_then(Value::as_str) {
                    let (section, page) = parse_section(url, &self.cfg.store_url);
                    self.last = Last { url: url.to_string(), section, page };
                }
                let summary = v
                    .get("window")
                    .and_then(Value::as_str)
                    .map(|w| format!("login window {w}"))
                    .or_else(|| v.get("signedIn").and_then(Value::as_bool).map(|s| format!("signed in: {s}")))
                    .or_else(|| v.get("restarted").map(|_| "browser restarted".to_string()))
                    .unwrap_or_else(|| format!("login {action}"));
                self.record("login", args, label, started, true, Some(summary), None, None, Vec::new(), None, None);
                Ok(v)
            }
            Err(err) => {
                self.record("login", args, label, started, false, None, Some(err.to_string()), None, Vec::new(), None, None);
                Err(err)
            }
        }
    }

    fn login_action(&mut self, action: &str) -> Result<Value> {
        match action {
            "open" => {
                // The window has to own the profile: a leftover headless Chrome
                // would swallow the launch and Chrome would forward the URL to
                // it instead of opening a window.
                if let Some(mut b) = self.browser.take() {
                    b.shutdown();
                }
                crate::browser::stop_profile_browsers(&self.cfg.profile);
                self.cfg.headless = false;
                let url = format!("{}/manage/dashboard", self.cfg.store_url);
                let browser = self.browser()?;
                browser.goto(&url)?;
                browser.detach();
                Ok(json!({
                    "window": "open",
                    "profile": browser.profile.to_string_lossy(),
                    "message": "Sign in to the store in the Chrome window that opened, then call bc_login with action \"done\".",
                }))
            }
            "done" => {
                let (signed, detail) = self.signed_in(true)?;
                if signed {
                    // Retire the sign-in window and carry on headless on the
                    // same profile, which now holds the session.
                    if let Some(mut b) = self.browser.take() {
                        b.shutdown();
                    }
                    crate::browser::stop_profile_browsers(&self.cfg.profile);
                    self.cfg.headless = true;
                    // ready() opens the new browser, restarts the recording and
                    // returns to the page the run was on.
                    self.ready(true)?;
                }
                Ok(json!({ "signedIn": signed, "headless": self.cfg.headless, "detail": detail }))
            }
            "restart" => {
                if let Some(mut b) = self.browser.take() {
                    b.shutdown();
                }
                let killed = crate::browser::stop_profile_browsers(&self.cfg.profile);
                self.ready(true)?;
                let (signed, detail) = self.signed_in(true)?;
                Ok(json!({ "restarted": true, "killed": killed, "signedIn": signed, "detail": detail }))
            }
            _ => {
                let (signed, detail) = self.signed_in(false).unwrap_or((false, Value::Null));
                Ok(json!({
                    "signedIn": signed,
                    "headless": self.cfg.headless,
                    "profile": self.cfg.profile.to_string_lossy(),
                    "detail": detail,
                }))
            }
        }
    }

    pub fn page(&mut self, mode: &str, max: u32, limit: u32) -> Result<Value> {
        self.trace("page", json!({ "mode": mode }), "page".into(), |ops| {
            let mut sig_before = ops.browser()?.sig().ok();
            let mut scan = ops
                .browser()?
                .scan(max, if mode == "elements" { 0 } else { limit }, mode != "elements")?;
            // The shell mounts its content frame from script, so the first read
            // can land before the section exists. One short second look saves a
            // caller from a false "the page is empty".
            let empty_content = |s: &Value| {
                let els = s.get("elements").and_then(Value::as_array).cloned().unwrap_or_default();
                els.iter().all(|e| e.get("f").and_then(Value::as_u64) == Some(0))
            };
            let shell_page = scan
                .get("url")
                .and_then(Value::as_str)
                .map(|u| u.contains("/manage") && !u.contains("/microapps/"))
                .unwrap_or(false);
            if shell_page && empty_content(&scan) {
                crate::browser::sleep(900);
                // Sample the fingerprint again right before the second scan, so
                // a content frame that loaded during the wait does not look
                // like the page moved under the scan.
                sig_before = ops.browser()?.sig().ok();
                if let Ok(again) = ops
                    .browser()?
                    .scan(max, if mode == "elements" { 0 } else { limit }, mode != "elements")
                    && !empty_content(&again) {
                        scan = again;
                    }
            }
            let url = scan.get("url").and_then(Value::as_str).unwrap_or("").to_string();
            let (section, page) = parse_section(&url, &ops.cfg.store_url);
            ops.last = Last { url, section: section.clone(), page: page.clone() };
            let elements = scan.get("elements").and_then(Value::as_array).cloned().unwrap_or_default();
            ops.refs = elements.iter().filter_map(ref_item_from).collect();
            // Pin the refs to the page they were scanned from. Both halves of
            // the fingerprint count: a same-URL re-render (a row deleted, a
            // filter applied in place) changes n or len without a navigation.
            let sig_now = ops.browser()?.sig().ok();
            let urls_of = |s: &Value| s.get("urls").and_then(Value::as_str).unwrap_or("").to_string();
            ops.refs_sig = match (sig_before, sig_now) {
                // Same frames before and after the scan, so the paths belong to
                // what was read. A frame that navigated inside that window makes
                // them untrustworthy. Counts may drift on a live page; pin the
                // sampled values and let the next action surface the drift.
                (Some(before), Some(now)) if urls_of(&before) == urls_of(&now) => {
                    let n = now.get("n").and_then(Value::as_u64).unwrap_or(0);
                    let len = now.get("len").and_then(Value::as_u64).unwrap_or(0);
                    Some(format!("{n}|{len}|{}", urls_of(&now)))
                }
                _ => None,
            };
            if ops.refs_sig.is_none() {
                // The page moved under the scan; its paths cannot be trusted.
                ops.refs.clear();
            }
            if let Some(session) = ops.session.as_ref() {
                let persisted: Vec<Value> = ops
                    .refs
                    .iter()
                    .map(|r| {
                        let mut item = r.identity.clone();
                        if let Some(obj) = item.as_object_mut() {
                            obj.insert("f".into(), json!(r.f));
                            obj.insert("p".into(), r.p.clone());
                            obj.insert("m".into(), json!(r.m));
                        }
                        item
                    })
                    .collect();
                let _ = session.save_ref_state(&persisted, ops.refs_sig.as_deref());
            }
            let count = elements.len();
            Ok(json!({
                "url": scan.get("url").cloned().unwrap_or(Value::Null),
                "title": scan.get("title").cloned().unwrap_or(Value::Null),
                "section": section,
                "page": page,
                "frames": scan.get("frames").cloned().unwrap_or(Value::Null),
                "headings": scan.get("headings").cloned().unwrap_or(Value::Null),
                "elements": if mode == "text" { Value::Array(Vec::new()) } else { Value::Array(elements) },
                "text": if mode == "elements" { Value::String(String::new()) } else { scan.get("text").cloned().unwrap_or(Value::Null) },
                "truncated": count as u32 >= max,
                "__summary": format!("{}{}{}: {} elements", section, if page.is_empty() { "" } else { " / " }, page, count),
            }))
        })
    }

    pub fn read(&mut self, limit: u32) -> Result<Value> {
        self.trace("read", json!({ "limit": limit }), "read".into(), |ops| {
            let text = ops.browser()?.op("text", json!({ "limit": limit }))?;
            let len = text.as_str().map(str::len).unwrap_or(0);
            Ok(json!({ "text": text, "__summary": format!("{len} chars of page text") }))
        })
    }

    pub fn query(&mut self, selector: &str, limit: u32) -> Result<Value> {
        self.trace("query", json!({ "selector": selector, "limit": limit }), format!("query {selector}"), |ops| {
            let rows = ops.browser()?.op("query", json!({ "selector": selector, "limit": limit }))?;
            let n = rows.as_array().map(|a| a.len()).unwrap_or(0);
            Ok(json!({ "rows": rows, "__summary": format!("{n} rows for {selector}") }))
        })
    }

    pub fn find(&mut self, text: &str) -> Result<Value> {
        self.trace("find", json!({ "text": text }), format!("find {text}"), |ops| {
            let hits = ops.browser()?.op("find", json!({ "text": text }))?;
            let n = hits.as_array().map(|a| a.len()).unwrap_or(0);
            Ok(json!({ "hits": hits, "__summary": format!("{n} matches for \"{text}\"") }))
        })
    }

    pub fn wait(
        &mut self,
        selector: Option<&str>,
        text: Option<&str>,
        url: Option<&str>,
        gone: bool,
        timeout_ms: u64,
    ) -> Result<Value> {
        let args = json!({ "selector": selector, "text": text, "url": url, "gone": gone });
        self.trace("wait", args, "wait".into(), |ops| {
            let started = Instant::now();
            if selector.is_none() && text.is_none() && url.is_none() {
                return Err(AppError::new("bad_request", "pass selector, text or url"));
            }
            // A bad selector or a dead connection is a real error, not an
            // absent element. Errors that a navigation can cause are retried.
            let probe = |r: Result<bool>| -> Result<bool> {
                match r {
                    Ok(v) => Ok(v),
                    Err(err) if err.message.contains("bad selector") => Err(err),
                    Err(err)
                        if matches!(
                            err.code.as_str(),
                            "browser_closed" | "browser_timeout" | "browser_io" | "browser_connect" | "bad_request"
                        ) =>
                    {
                        Err(err)
                    }
                    Err(_) => Ok(false),
                }
            };
            while started.elapsed().as_millis() < timeout_ms as u128 {
                let hit = if let Some(sel) = selector {
                    let r = ops
                        .browser()?
                        .op("query", json!({ "selector": sel, "limit": 1 }))
                        .map(|r| r.as_array().map(|a| !a.is_empty()).unwrap_or(false));
                    probe(r)?
                } else if let Some(t) = text {
                    let r = ops
                        .browser()?
                        .op("find", json!({ "text": t }))
                        .map(|r| r.as_array().map(|a| !a.is_empty()).unwrap_or(false));
                    probe(r)?
                } else if let Some(u) = url {
                    let r = ops
                        .browser()?
                        .sig()
                        .map(|s| s.get("urls").and_then(Value::as_str).unwrap_or("").contains(u));
                    probe(r)?
                } else {
                    return Err(AppError::new("bad_request", "pass selector, text or url"));
                };
                if hit != gone {
                    let summary = if hit { "appeared" } else { "disappeared" };
                    return Ok(json!({ "found": hit, "ms": started.elapsed().as_millis(), "__summary": summary }));
                }
                crate::browser::sleep(200);
            }
            Ok(json!({ "found": false, "timedOut": true, "ms": started.elapsed().as_millis(), "__summary": "timed out" }))
        })
    }

    /* --------------------------------------------------------------- write */

    pub fn open(&mut self, path: Option<&str>) -> Result<Value> {
        self.trace("goto", json!({ "path": path }), "open control panel".into(), |ops| {
            let left = ops.last.url.clone();
            let store = ops.cfg.store_url.clone();
            let url = path.map(|p| absolute_url(&store, p)).unwrap_or_else(|| format!("{store}/manage/dashboard"));
            ops.browser()?.goto(&url)?;
            ops.touch();
            Ok(json!({
                "url": ops.last.url,
                "section": ops.last.section,
                "__undo": undo_location(&left, &ops.last.url),
                "__summary": format!("opened {}", ops.last.section),
            }))
        })
    }

    pub fn goto(&mut self, path: &str) -> Result<Value> {
        self.trace("goto", json!({ "path": path }), format!("go to {path}"), |ops| {
            let left = ops.last.url.clone();
            let target = absolute_url(&ops.cfg.store_url, path);
            ops.browser()?.goto(&target)?;
            ops.touch();
            Ok(json!({
                "url": ops.last.url,
                "section": ops.last.section,
                "page": ops.last.page,
                "__undo": undo_location(&left, &ops.last.url),
                "__summary": format!("went to {}{}", ops.last.section, if ops.last.page.is_empty() { String::new() } else { format!(" / {}", ops.last.page) }),
            }))
        })
    }

    fn resolve_ref(&mut self, r: &Value) -> Result<Value> {
        let idx = r
            .as_u64()
            .ok_or_else(|| AppError::new("bad_request", "ref must be a number from a bc_page scan"))? as usize;
        // A ref is a position in a frame, not an identity: after a navigation
        // the same path is a different element. Say so instead of clicking it.
        let Some(saved) = self.refs_sig.clone() else {
            // No fingerprint means these refs came from another run; the page
            // may be anywhere.
            return Err(AppError::new(
                "stale_ref",
                "these refs came from an earlier run; call bc_page for fresh refs".to_string(),
            ));
        };
        let sig = self.browser().and_then(|b| b.sig()).map_err(|e| {
            AppError::new(
                "stale_ref",
                format!("could not confirm the page is unchanged ({e}); call bc_page again for fresh refs"),
            )
        })?;
        let n = sig.get("n").and_then(Value::as_u64).unwrap_or(0);
        let len = sig.get("len").and_then(Value::as_u64).unwrap_or(0);
        let urls = sig.get("urls").and_then(Value::as_str).unwrap_or("");
        if format!("{n}|{len}|{urls}") != saved {
            return Err(AppError::new(
                "stale_ref",
                "the page changed since the last bc_page scan; call bc_page again for fresh refs".to_string(),
            ));
        }
        let stored = self
            .refs
            .get(idx)
            .map(|r| {
                (
                    json!({ "f": r.f, "p": r.p, "m": r.m }),
                    r.identity.clone(),
                )
            })
            .or_else(|| {
                self.session.as_ref().and_then(|s| s.load_refs().get(idx).cloned()).map(|hit| {
                    let loc = json!({ "f": hit.get("f"), "p": hit.get("p"), "m": hit.get("m") });
                    let identity = json!({
                        "role": hit.get("role"),
                        "name": hit.get("name"),
                        "href": hit.get("href"),
                        "rowText": hit.get("rowText"),
                    });
                    (loc, identity)
                })
            });
        let Some((locator, identity)) = stored else {
            return Err(AppError::new(
                "stale_ref",
                format!("ref {idx} is not in the last page scan. Call bc_page again; refs expire when the page changes."),
            ));
        };
        // A fingerprint can stay equal while rows reorder in place (sorting a
        // table). Confirm the element at this ref is still the same control.
        let live = self.browser()?.op("locate", locator.clone())?;
        if live.get("ok").and_then(Value::as_bool) != Some(true) {
            return Err(AppError::new(
                "stale_ref",
                format!("ref {idx} is no longer on the page; call bc_page again for fresh refs"),
            ));
        }
        for key in ["role", "name", "href", "rowText"] {
            let expected = identity.get(key).cloned().unwrap_or(Value::Null);
            if expected.is_null() {
                continue;
            }
            let actual = live.get(key).cloned().unwrap_or(Value::Null);
            if expected != actual {
                return Err(AppError::new(
                    "stale_ref",
                    format!("the element at ref {idx} changed ({key} is now {}); call bc_page again for fresh refs", actual),
                ));
            }
        }
        Ok(json!({ "f": locator.get("f"), "p": locator.get("p"), "m": locator.get("m") }))
    }

    pub fn click(&mut self, ref_: Option<&Value>, selector: Option<&str>, text: Option<&str>) -> Result<Value> {
        let label = match (ref_, selector, text) {
            (Some(r), _, _) => format!("click ref {r}"),
            (_, Some(s), _) => format!("click {s}"),
            (_, _, Some(t)) => format!("click \"{t}\""),
            _ => "click".to_string(),
        };
        let args = json!({ "ref": ref_, "selector": selector, "text": text });
        self.trace("click", args, label, |ops| {
            let target = match ref_ {
                Some(r) => ops.resolve_ref(r)?,
                None => json!({ "selector": selector, "text": text }),
            };
            let hit = {
                let browser = ops.browser()?;
                if target.get("p").is_some() {
                    browser.op("locate", target)?
                } else {
                    browser.op("seek", target)?
                }
            };
            if hit.get("ok").and_then(Value::as_bool) != Some(true) {
                return Err(AppError::new(
                    "not_found",
                    hit.get("reason").and_then(Value::as_str).unwrap_or("element not found").to_string(),
                ));
            }
            let x = hit.get("x").and_then(Value::as_i64).unwrap_or(-1);
            let y = hit.get("y").and_then(Value::as_i64).unwrap_or(-1);
            let browser = ops.browser()?;
            browser.click_point(x, y)?;
            browser.settle(8000);
            let name = hit.get("name").and_then(Value::as_str).unwrap_or("");
            let role = hit.get("role").and_then(Value::as_str).unwrap_or("element");
            Ok(json!({ "clicked": name, "role": role, "x": x, "y": y, "__summary": format!("clicked {role} \"{name}\"") }))
        })
    }

    pub fn type_into(
        &mut self,
        ref_: Option<&Value>,
        selector: Option<&str>,
        text: Option<&str>,
        value: &str,
        submit: bool,
    ) -> Result<Value> {
        let label = match (ref_, selector, text) {
            (Some(r), _, _) => format!("type into ref {r}"),
            (_, Some(s), _) => format!("type into {s}"),
            (_, _, Some(t)) => format!("type into \"{t}\""),
            _ => "type".to_string(),
        };
        let args = json!({ "ref": ref_, "selector": selector, "text": text, "value": value, "submit": submit });
        self.trace("type", args, label, |ops| {
            let target = match ref_ {
                Some(r) => ops.resolve_ref(r)?,
                None if selector.is_none() && text.is_none() => json!({ "focused": true }),
                None => json!({ "selector": selector, "text": text }),
            };
            let (name, before, after, loc, editable) = ops.type_value(&target, value, submit)?;
            let mut out = json!({
                "field": name,
                "typed": value,
                "value": after,
                "submitted": submit,
                "__summary": format!("typed into \"{name}\"{}", if submit { " and pressed Enter" } else { "" }),
            });
            // A rich-text editable has no value property and its markup cannot
            // be put back as plain text, so it gets no undo recipe.
            if !editable {
                let mut undo = undo_text(&name, &before, &after);
                undo["loc"] = loc;
                out["__undo"] = undo;
            }
            Ok(out)
        })
    }

    /// Put text into a field and report the field's name, what it held before
    /// and what it holds now, the stable locator of the field and whether it
    /// is a contenteditable element.
    fn type_value(&mut self, target: &Value, value: &str, submit: bool) -> Result<(String, String, String, Value, bool)> {
        let hit = self.find_field(target)?;
        let name = hit.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        if hit.get("typeable").and_then(Value::as_bool) == Some(false) {
            return Err(AppError::new(
                "not_a_field",
                format!("\"{name}\" is a {}; target a text field instead", hit.get("role").and_then(Value::as_str).unwrap_or("control")),
            ));
        }
        let before = hit.get("value").and_then(Value::as_str).unwrap_or("").to_string();
        let editable = hit.get("editable").and_then(Value::as_bool).unwrap_or(false);
        let x = hit.get("x").and_then(Value::as_i64).unwrap_or(-1);
        let y = hit.get("y").and_then(Value::as_i64).unwrap_or(-1);
        let has_p = hit.get("p").map(|v| !v.is_null()).unwrap_or(false);
        let has_m = hit.get("m").and_then(Value::as_str).is_some();
        let concrete = if has_p || has_m {
            json!({ "f": hit.get("f"), "p": hit.get("p"), "m": hit.get("m") })
        } else {
            target.clone()
        };
        let loc = field_loc(&hit);
        {
            let browser = self.browser()?;
            let focused = (has_p || has_m)
                && browser
                    .op("focus", json!({ "f": hit.get("f"), "p": hit.get("p"), "m": hit.get("m") }))
                    .map(|v| v.get("ok").and_then(Value::as_bool) == Some(true))
                    .unwrap_or(false);
            if !focused {
                browser.click_point(x, y)?;
            }
            let _ = browser.op("clearField", json!({ "f": hit.get("f"), "p": hit.get("p"), "m": hit.get("m") }));
            browser.insert_text(value)?;
            if submit {
                browser.key("Enter")?;
            }
            browser.settle(8000);
        }
        let after = self.find_field(&concrete)
            .ok()
            .and_then(|v| v.get("value").and_then(Value::as_str).map(str::to_string))
            .unwrap_or_default();
        Ok((name, before, after, loc, editable))
    }

    /// Find a field by frame path, selector or label, or say it is not there.
    fn find_field(&mut self, target: &Value) -> Result<Value> {
        let browser = self.browser()?;
        let hit = if target.get("p").is_some() {
            browser.op("locate", target.clone())?
        } else {
            browser.op("seek", target.clone())?
        };
        if hit.get("ok").and_then(Value::as_bool) != Some(true) {
            return Err(AppError::new(
                "not_found",
                hit.get("reason").and_then(Value::as_str).unwrap_or("field not found").to_string(),
            ));
        }
        Ok(hit)
    }

    pub fn select(
        &mut self,
        ref_: Option<&Value>,
        selector: Option<&str>,
        text: Option<&str>,
        value: &str,
    ) -> Result<Value> {
        let label = format!(
            "select {value} in {}",
            ref_.map(|r| format!("ref {r}")).or_else(|| selector.map(str::to_string)).unwrap_or_else(|| "field".into())
        );
        let args = json!({ "ref": ref_, "selector": selector, "text": text, "value": value });
        self.trace("select", args, label, |ops| {
            let target = match ref_ {
                Some(r) => ops.resolve_ref(r)?,
                None => json!({ "selector": selector, "text": text }),
            };
            let (name, before, after, loc) = ops.set_selected(&target, value)?;
            let mut undo = undo_selected(&name, &before, &after);
            undo["loc"] = loc;
            Ok(json!({
                "selected": value,
                "value": after,
                "__undo": undo,
                "__summary": format!("selected \"{value}\""),
            }))
        })
    }

    /// Set a select's value and report its name, the value before, the value
    /// now and the field's locator.
    fn set_selected(&mut self, target: &Value, value: &str) -> Result<(String, String, String, Value)> {
        let hit = self.find_field(target)?;
        let name = hit.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        let before = hit.get("value").and_then(Value::as_str).unwrap_or("").to_string();
        let loc = field_loc(&hit);
        let result = self.browser()?.op(
            "setValue",
            json!({ "f": hit.get("f"), "p": hit.get("p"), "m": hit.get("m"), "value": value }),
        )?;
        if result.get("ok").and_then(Value::as_bool) == Some(false) {
            return Err(AppError::new(
                "not_found",
                result.get("reason").and_then(Value::as_str).unwrap_or("the select has no such option").to_string(),
            ));
        }
        self.browser()?.settle(8000);
        let after = result.get("value").and_then(Value::as_str).unwrap_or("").to_string();
        Ok((name, before, after, loc))
    }

    pub fn check(&mut self, ref_: Option<&Value>, selector: Option<&str>, text: Option<&str>, state: Option<bool>) -> Result<Value> {
        let args = json!({ "ref": ref_, "selector": selector, "text": text, "state": state });
        let label = format!("check {} {:?}", text.or(selector).unwrap_or("ref"), state);
        self.trace("check", args, label, |ops| {
            let target = match ref_ {
                Some(r) => ops.resolve_ref(r)?,
                None => json!({ "selector": selector, "text": text }),
            };
            let (name, before, after, loc) = ops.set_checked(&target, state)?;
            let mut undo = undo_checked(&name, before, after);
            undo["loc"] = loc;
            Ok(json!({
                "field": name,
                "checked": after,
                "__undo": undo,
                "__summary": format!("{} \"{name}\"", if after { "checked" } else { "unchecked" }),
            }))
        })
    }

    /// Set one checkbox or radio and report its name, its state before, its
    /// state now and the control's locator.
    fn set_checked(&mut self, target: &Value, state: Option<bool>) -> Result<(String, bool, bool, Value)> {
        let hit = self.find_field(target)?;
        let before = hit.get("checked").and_then(Value::as_bool).unwrap_or(false);
        let loc = field_loc(&hit);
        let node = if target.get("p").is_some() || target.get("m").and_then(Value::as_str).is_some() {
            target
        } else {
            &hit
        };
        let mut set = json!({ "f": node.get("f"), "p": node.get("p"), "m": node.get("m") });
        if let Some(want) = state {
            set["checked"] = json!(want);
        }
        let result = self.browser()?.op("setChecked", set)?;
        let name = result.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        let after = result.get("checked").and_then(Value::as_bool).unwrap_or(false);
        Ok((name, before, after, loc))
    }

    pub fn check_many(&mut self, on: &[String], off: &[String]) -> Result<Value> {
        let args = json!({ "on": on, "off": off });
        self.trace("check_many", args, format!("check {} on, {} off", on.len(), off.len()), |ops| {
            let mut names: Vec<String> = on.iter().cloned().collect();
            names.extend(off.iter().cloned());
            let was = ops.browser()?.op("readChecked", json!({ "names": names }))?;
            let r = ops.browser()?.op("setCheckedMany", json!({ "on": on, "off": off }))?;
            let changed = r.get("changed").and_then(Value::as_u64).unwrap_or(0);
            let missed = r.get("missed").and_then(Value::as_array).cloned().unwrap_or_default();
            let not_found = r.get("notFound").and_then(Value::as_array).cloned().unwrap_or_default();
            // Read the state back so the recipe records what actually changed,
            // and only for boxes that were found on the page.
            let now = ops.browser()?.op("readChecked", json!({ "names": names }))?;
            let after_map: std::collections::HashMap<String, bool> = now
                .get("values")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|v| {
                    Some((
                        v.get("name").and_then(Value::as_str)?.to_lowercase(),
                        v.get("checked").and_then(Value::as_bool)?,
                    ))
                })
                .collect();
            let mut undo: Vec<Value> = Vec::new();
            for item in was.get("values").and_then(Value::as_array).into_iter().flatten() {
                let name = item.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                let Some(before) = item.get("checked").and_then(Value::as_bool) else { continue };
                let Some(after) = after_map.get(&name.to_lowercase()).copied() else { continue };
                if before != after {
                    undo.push(undo_checked(&name, before, after));
                }
            }
            Ok(json!({
                "changed": changed,
                "missed": missed,
                "notFound": not_found,
                "__undo": json!({ "kind": "checked_many", "items": undo }),
                "__summary": format!("set {changed} checkboxes"),
            }))
        })
    }

    /// Put back what an earlier action of this run replaced. A revert is an
    /// action of its own and records what it replaced, so it can be reverted
    /// in turn, which applies the original action again.
    pub fn revert(&mut self, seq: u64) -> Result<Value> {
        self.trace("revert", json!({ "seq": seq }), format!("revert action {seq}"), |ops| {
            let line = ops
                .session
                .as_ref()
                .ok_or_else(|| AppError::new("no_session", "there is no run to revert in"))?
                .action(seq)
                .map_err(|message| AppError::new("not_revertible", message))?;
            let tool = line.get("tool").and_then(Value::as_str).unwrap_or("action").to_string();
            let undo = line
                .get("undo")
                .filter(|u| !u.is_null())
                .cloned()
                .ok_or_else(|| AppError::new("not_revertible", format!("action {seq} ({tool}) did not change a value that can be put back")))?;
            let (newest, undone) = ops
                .session
                .as_ref()
                .map(|s| s.chain_head(seq))
                .unwrap_or((seq, false));
            if newest != seq {
                let state = if undone { "was put back by" } else { "is in place again through" };
                let next = if undone { "to apply it again" } else { "to undo it again" };
                return Err(AppError::new(
                    "not_the_newest",
                    format!("action {seq} {state} action {newest}. Revert {newest} {next}."),
                ));
            }
            let page = undo
                .get("page")
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| line.get("url").and_then(Value::as_str).map(str::to_string))
                .unwrap_or_default();
            let (undone, summary, reopened) = ops.apply_undo(&undo, &page)?;
            Ok(json!({
                "reverted": seq,
                "reopened": reopened,
                "summary": summary,
                "__undo": undone,
                "__reverts": seq,
                "__summary": summary,
            }))
        })
    }

    /// Apply one recorded recipe and return the recipe for undoing this call.
    fn apply_undo(&mut self, undo: &Value, page: &str) -> Result<(Value, String, bool)> {
        let kind = undo.get("kind").and_then(Value::as_str).unwrap_or("").to_string();
        let name = undo.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        let target = undo_target(undo, &name);
        match kind.as_str() {
            "location" => {
                let left = self.last.url.clone();
                let before = undo.get("before").and_then(Value::as_str).unwrap_or("").to_string();
                self.browser()?.goto(&before)?;
                self.touch();
                Ok((undo_location(&left, &before), format!("went back to {}", undo_page_name(&before)), false))
            }
            "text" => {
                let reopened = self.return_to(page)?;
                let before = undo.get("before").and_then(Value::as_str).unwrap_or("").to_string();
                let live = self.find_field(&target)?;
                verify_identity(undo, &live)?;
                verify_after("text", &live, undo)?;
                let (found, now, restored, loc, editable) = self.type_value(&target, &before, false)?;
                let recipe = if editable {
                    Value::Null
                } else {
                    let mut recipe = undo_text(&found, &now, &restored);
                    recipe["loc"] = loc;
                    recipe["page"] = json!(self.last.url);
                    recipe
                };
                Ok((recipe, reopened_note(reopened, &format!("put the earlier text back in \"{found}\"")), reopened))
            }
            "checked" => {
                let reopened = self.return_to(page)?;
                let before = undo.get("before").and_then(Value::as_bool).unwrap_or(false);
                let live = self.find_field(&target)?;
                verify_identity(undo, &live)?;
                verify_after("checked", &live, undo)?;
                let (found, now, restored, loc) = self.set_checked(&target, Some(before))?;
                let mut recipe = undo_checked(&found, now, restored);
                recipe["loc"] = loc;
                recipe["page"] = json!(self.last.url);
                Ok((recipe, reopened_note(reopened, &format!("{} \"{found}\"", if restored { "checked" } else { "unchecked" })), reopened))
            }
            "selected" => {
                let reopened = self.return_to(page)?;
                let before = undo.get("before").and_then(Value::as_str).unwrap_or("").to_string();
                let live = self.find_field(&target)?;
                verify_identity(undo, &live)?;
                verify_after("selected", &live, undo)?;
                let (found, now, restored, loc) = self.set_selected(&target, &before)?;
                let mut recipe = undo_selected(&found, &now, &restored);
                recipe["loc"] = loc;
                recipe["page"] = json!(self.last.url);
                Ok((recipe, reopened_note(reopened, &format!("put the earlier choice back in \"{found}\"")), reopened))
            }
            "checked_many" => {
                let reopened = self.return_to(page)?;
                let items: Vec<Value> = undo
                    .get("items")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter(|item| {
                                item.get("name")
                                    .and_then(Value::as_str)
                                    .map(|n| !n.is_empty())
                                    .unwrap_or(false)
                            })
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default();
                if items.is_empty() {
                    return Err(AppError::new("not_revertible", "this action recorded no checkboxes to put back"));
                }
                let mut on: Vec<String> = Vec::new();
                let mut off: Vec<String> = Vec::new();
                for item in &items {
                    let label = item.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                    if item.get("before").and_then(Value::as_bool).unwrap_or(false) {
                        on.push(label);
                    } else {
                        off.push(label);
                    }
                }
                let result = self.browser()?.op("setCheckedMany", json!({ "on": on, "off": off }))?;
                let changed = result.get("changed").and_then(Value::as_u64).unwrap_or(0);
                let failed: std::collections::HashSet<String> = ["missed", "notFound"]
                    .iter()
                    .flat_map(|k| result.get(*k).and_then(Value::as_array).cloned().unwrap_or_default())
                    .filter_map(|v| v.as_str().map(|s| s.to_lowercase()))
                    .collect();
                let kept: Vec<Value> = items
                    .iter()
                    .filter(|item| {
                        !failed.contains(
                            &item.get("name").and_then(Value::as_str).unwrap_or("").to_lowercase(),
                        )
                    })
                    .cloned()
                    .collect();
                if changed == 0 || kept.is_empty() {
                    let names: Vec<String> = items
                        .iter()
                        .filter_map(|item| item.get("name").and_then(Value::as_str).map(str::to_string))
                        .collect();
                    return Err(AppError::new(
                        "not_found",
                        format!("none of the checkboxes ({}) could be put back", names.join(", ")),
                    ));
                }
                let mut undone = undo_checked_many(Some(&Value::Array(kept.clone())));
                // Reverting this revert must reopen the page the restoration
                // happened on, not the page the original action started from.
                undone["page"] = json!(self.last.url);
                let summary = if failed.is_empty() {
                    format!("put back {} checkboxes", kept.len())
                } else {
                    let mut missing: Vec<String> = items
                        .iter()
                        .filter_map(|item| item.get("name").and_then(Value::as_str).map(str::to_string))
                        .filter(|n| failed.contains(&n.to_lowercase()))
                        .collect();
                    missing.sort();
                    format!("put back {} checkboxes; could not put back: {}", kept.len(), missing.join(", "))
                };
                Ok((undone, reopened_note(reopened, &summary), reopened))
            }
            other => Err(AppError::new("not_revertible", format!("nothing knows how to put back a {other}"))),
        }
    }

    /// Go back to the page an action happened on, unless we are already there.
    fn return_to(&mut self, page: &str) -> Result<bool> {
        if page.is_empty() || same_page(&self.last.url, page) {
            return Ok(false);
        }
        self.browser()?.goto(page)?;
        self.touch();
        Ok(true)
    }

    pub fn next_page(&mut self, direction: &str) -> Result<Value> {
        let label = format!("page {direction}");
        self.trace("next_page", json!({ "direction": direction }), label, |ops| {
            let (before_rows, before_text) = ops.row_state()?;
            let names: &[&str] = if direction == "prev" { &["Previous", "Prev", "«"] } else { &["Next", "Next page", "»"] };
            let mut clicked = None;
            for name in names {
                // Exact, enabled match only: "Prev" must not click "Preview",
                // and a disabled Next button changes nothing.
                if let Ok(hit) = ops.browser()?.op("seek", json!({ "text": name, "exact": true }))
                    && hit.get("ok").and_then(Value::as_bool) == Some(true)
                    && hit.get("disabled").and_then(Value::as_bool) != Some(true)
                {
                    let x = hit.get("x").and_then(Value::as_i64).unwrap_or(-1);
                    let y = hit.get("y").and_then(Value::as_i64).unwrap_or(-1);
                    ops.browser()?.click_point(x, y)?;
                    ops.browser()?.settle(8000);
                    clicked = Some(name.to_string());
                    break;
                }
            }
            let Some(control) = clicked else {
                return Ok(json!({ "turned": false, "reason": format!("no {direction} control on this page"), "__summary": "no pager" }));
            };
            let (after_rows, after_text) = ops.row_state()?;
            if after_rows == before_rows && after_text == before_text {
                return Ok(json!({
                    "turned": false,
                    "control": control,
                    "rowsBefore": before_rows,
                    "rowsAfter": after_rows,
                    "reason": format!("clicked {control} but the page did not change"),
                    "__summary": "page did not change",
                }));
            }
            Ok(json!({
                "turned": true,
                "control": control,
                "rowsBefore": before_rows,
                "rowsAfter": after_rows,
                "__summary": format!("turned the page with {control}: {before_rows} to {after_rows} rows"),
            }))
        })
    }

    /// Row count plus the row content and page text, to tell whether a pager
    /// click actually moved to another page even when the heading is the same.
    fn row_state(&mut self) -> Result<(usize, Value)> {
        let queried = self.browser()?.op("query", json!({ "selector": "table tbody tr", "limit": 60 })).ok();
        let rows_list = queried
            .as_ref()
            .and_then(|v| v.get("rows").or(Some(v)))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let count = rows_list.len();
        let text = self.browser()?.op("text", json!({ "limit": 4000 })).ok().unwrap_or(Value::Null);
        Ok((count, json!({ "rows": rows_list, "text": text })))
    }

    pub fn key(&mut self, combo: &str) -> Result<Value> {
        self.trace("key", json!({ "combo": combo }), format!("press {combo}"), |ops| {
            ops.browser()?.key(combo)?;
            ops.browser()?.settle(8000);
            Ok(json!({ "key": combo, "__summary": format!("pressed {combo}") }))
        })
    }

    pub fn scroll(&mut self, direction: &str, amount: Option<i64>) -> Result<Value> {
        self.trace("scroll", json!({ "direction": direction, "amount": amount }), format!("scroll {direction}"), |ops| {
            let r = ops.browser()?.op("scroll", json!({ "dir": direction, "amount": amount }))?;
            let pct = r.get("pct").and_then(Value::as_i64).unwrap_or(0);
            Ok(json!({ "scroll": r, "__summary": format!("scrolled to {pct}%") }))
        })
    }

    /// Attach a local file to a file input, the one action a page cannot do
    /// itself. Reports the input's value so a caller sees it took.
    pub fn upload(
        &mut self,
        ref_: Option<&Value>,
        selector: Option<&str>,
        text: Option<&str>,
        path: &str,
    ) -> Result<Value> {
        let args = json!({ "ref": ref_, "selector": selector, "text": text, "path": path });
        let label = format!("upload {}", path.rsplit('/').next().unwrap_or(path));
        self.trace("upload", args, label, |ops| {
            if !std::path::Path::new(path).exists() {
                return Err(AppError::new("not_found", format!("no file at {path}")));
            }
            let target = match ref_ {
                Some(r) => ops.resolve_ref(r)?,
                None => json!({ "selector": selector, "text": text }),
            };
            let hit = {
                let browser = ops.browser()?;
                if target.get("p").is_some() {
                    browser.op("locate", target.clone())?
                } else {
                    browser.op("seek", target.clone())?
                }
            };
            if hit.get("ok").and_then(Value::as_bool) != Some(true) {
                return Err(AppError::new(
                    "not_found",
                    hit.get("reason").and_then(Value::as_str).unwrap_or("no file input matched").to_string(),
                ));
            }
            let name = hit.get("name").and_then(Value::as_str).unwrap_or("file input").to_string();
            let node = if target.get("p").is_some() || target.get("m").and_then(Value::as_str).is_some() {
                target
            } else {
                json!({ "f": hit.get("f"), "p": hit.get("p"), "m": hit.get("m") })
            };
            ops.browser()?.set_file(node, path)?;
            let value = ops
                .browser()?
                .op("locate", json!({ "f": hit.get("f"), "p": hit.get("p"), "m": hit.get("m") }))
                .ok()
                .and_then(|v| v.get("value").and_then(Value::as_str).map(str::to_string))
                .unwrap_or_default();
            let file = path.rsplit('/').next().unwrap_or(path).to_string();
            Ok(json!({
                "field": name,
                "file": file,
                "value": value,
                "__summary": format!("attached {file} to \"{name}\""),
            }))
        })
    }

    /// Click a viewport point. The escape hatch for anything the DOM cannot
    /// reach: a modal in a closed shadow root, a canvas, a plugin portal.
    pub fn click_at(&mut self, x: i64, y: i64) -> Result<Value> {
        self.trace("click_at", json!({ "x": x, "y": y }), format!("click at {x},{y}"), |ops| {
            ops.browser()?.click_point(x, y)?;
            ops.browser()?.settle(8000);
            Ok(json!({ "x": x, "y": y, "__summary": format!("clicked at {x},{y}") }))
        })
    }

    pub fn screenshot(&mut self, label: &str) -> Result<Value> {
        self.trace("screenshot", json!({ "label": label }), format!("screenshot {label}"), |ops| {
            let (name, dir) = {
                let session = ops
                    .session
                    .as_mut()
                    .ok_or_else(|| AppError::new("no_session", "no run open"))?;
                (format!("{:03}-{}.png", session.next_seq()?, session::slugify(label)), session.dir.clone())
            };
            let file = dir.join("steps").join(name);
            ops.browser()?.screenshot(&file)?;
            Ok(json!({ "file": file.to_string_lossy(), "__summary": format!("screenshot {label}") }))
        })
    }

    /* ------------------------------------------------------------- session */

    pub fn control(&mut self, action: &str, label: Option<&str>) -> Result<Value> {
        match action {
            "stop" => {
                if self.session.is_none()
                    && let Some(p) = session::read_pointer().filter(|p| p.dir.exists()) {
                        self.session = Some(Session::attach(p.dir)?);
                    }
                session::clear_pointer();
                self.recording = false;
                let Some(session) = self.session.take() else {
                    return Ok(json!({ "stopped": false, "reason": "no active session" }));
                };
                if let Some(browser) = self.browser.as_mut() {
                    browser.pump(500);
                    // End the video on the run's final state, not on whichever
                    // paint happened to be the last one we read.
                    let frame = session.dir.join("frames").join("zz-final.jpg");
                    if browser.screenshot_jpeg(&frame, 70).is_ok() {
                        session.add_frame("frames/zz-final.jpg");
                    }
                }
                session.stop(&self.cfg.store_url)
            }
            "start" => {
                self.ready(true)?;
                Ok(json!({
                    "started": true,
                    "dir": self.session.as_ref().map(|s| s.dir.to_string_lossy().to_string()),
                }))
            }
            "log" => Ok(json!({
                "dir": self.session.as_ref().map(|s| s.dir.to_string_lossy().to_string()),
                "lines": self.session.as_ref().map(|s| s.tail(50)).unwrap_or_default(),
            })),
            "list" => Ok(json!({ "sessions": list_sessions(10) })),
            _ => {
                self.ready(true)?;
                Ok(json!({
                    "active": self.session.is_some(),
                    "label": label,
                    "session": self.session.as_ref().map(Session::info),
                    "recent": self.session.as_ref().map(|s| s.tail(5)).unwrap_or_default(),
                    "last": { "url": self.last.url, "section": self.last.section, "page": self.last.page },
                }))
            }
        }
    }

    /* ----------------------------------------------------------- knowledge */

    pub fn nav(&self, query: Option<&str>) -> Result<Value> {
        let map: Value = serde_json::from_str(NAVMAP).unwrap_or_else(|_| json!({ "sections": [] }));
        let q = query.map(|s| s.to_lowercase()).unwrap_or_default();
        let mut sections = Vec::new();
        for section in map.get("sections").and_then(Value::as_array).cloned().unwrap_or_default() {
            let name = section.get("name").and_then(Value::as_str).unwrap_or("").to_string();
            let pages: Vec<Value> = section
                .get("pages")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter(|p| {
                    if q.is_empty() {
                        return true;
                    }
                    let hay = format!(
                        "{} {} {} {}",
                        name,
                        p.get("name").and_then(Value::as_str).unwrap_or(""),
                        p.get("path").and_then(Value::as_str).unwrap_or(""),
                        p.get("note").and_then(Value::as_str).unwrap_or("")
                    )
                    .to_lowercase();
                    hay.contains(&q)
                })
                .collect();
            if q.is_empty() || !pages.is_empty() {
                let mut s = section.clone();
                if let Some(obj) = s.as_object_mut() {
                    obj.insert("pages".into(), Value::Array(pages));
                }
                sections.push(s);
            }
        }
        Ok(json!({
            "generatedAt": map.get("generatedAt"),
            "store": self.cfg.store_url,
            "sections": sections,
        }))
    }

    pub fn access(&self, role: Option<&str>) -> Value {
        match role {
            None | Some("") => json!({ "markdown": ACCESS }),
            Some(r) => match ACCESS.to_lowercase().find(&r.to_lowercase()) {
                None => json!({ "markdown": ACCESS, "note": format!("no section headed \"{r}\"") }),
                Some(i) => {
                    let start = ACCESS[..i].rfind("\n#").map(|s| s + 1).unwrap_or(0);
                    let end = ACCESS[i..].find("\n## ").map(|e| i + e).unwrap_or(ACCESS.len());
                    json!({ "markdown": &ACCESS[start..end] })
                }
            },
        }
    }

    /// Text of every element matching a selector, for column headers and the like.
    pub fn browser_texts(&mut self, selector: &str, limit: u32) -> Result<Vec<String>> {
        let rows = self.browser()?.op("query", json!({ "selector": selector, "limit": limit }))?;
        Ok(rows
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|r| r.get("text").and_then(Value::as_str))
                    .map(|t| t.trim().to_string())
                    .filter(|t| !t.is_empty())
                    .collect()
            })
            .unwrap_or_default())
    }

    /// How many rows the largest table on the page holds right now.
    pub fn browser_rows(&mut self) -> Result<usize> {
        let rows = self.browser()?.op("query", json!({ "selector": "table tbody tr", "limit": 300 }))?;
        Ok(rows.as_array().map(|a| a.len()).unwrap_or(0))
    }

    /// Capture the current page as a JPEG, for the feature docs.
    pub fn screenshot_jpeg_to(&mut self, file: &std::path::Path, quality: u8) -> Result<()> {
        self.browser()?.screenshot_jpeg(file, quality)
    }

    /// Raw position lookup and press, used by the map crawler: it drives dozens
    /// of menu clicks that are not work worth auditing as steps.
    pub fn locate(&mut self, f: u64, path: Value) -> Result<Value> {
        self.browser()?.op("locate", json!({ "f": f, "p": path }))
    }

    pub fn click_point(&mut self, x: i64, y: i64) -> Result<()> {
        self.browser()?.click_point(x, y)
    }

    pub fn save_store(&mut self, url: &str) -> Result<Value> {
        let next = url.trim_end_matches('/').to_string();
        let changed = next != self.cfg.store_url;
        let previous = self.cfg.store_url.clone();
        if changed {
            let had_browser = self.browser.is_some();
            // Move the open browser first: if the store cannot be opened, the
            // saved address must not change out from under the running one.
            if had_browser {
                self.cfg.store_url = next.clone();
                let target = format!("{next}/manage/dashboard");
                if let Err(error) = self.browser()?.goto(&target) {
                    self.cfg.store_url = previous.clone();
                    self.reset_store_view();
                    self.return_to_previous_store(&previous);
                    return Err(error);
                }
            }
            if let Err(error) = config::save_store(url) {
                self.cfg.store_url = previous.clone();
                self.reset_store_view();
                self.return_to_previous_store(&previous);
                return Err(error);
            }
            self.cfg.store_url = next;
            // A page remembered for another store must not be resumed, and the
            // open browser must not stay on the old store's page.
            session::clear_last_url();
            self.reset_store_view();
            if self.browser.is_some() {
                self.touch();
            }
        }
        Ok(json!({ "storeUrl": self.cfg.store_url }))
    }

    fn reset_store_view(&mut self) {
        self.last = Last::default();
        self.refs.clear();
        self.refs_sig = None;
    }

    /// After a failed store switch, put the browser back on the old store.
    /// If that cannot be confirmed, drop the connection so the next action
    /// starts a fresh browser instead of acting on the new store's page.
    fn return_to_previous_store(&mut self, previous: &str) {
        if previous.is_empty() {
            self.browser = None;
            return;
        }
        let back = format!("{previous}/manage/dashboard");
        let moved = self.browser.as_mut().is_some_and(|b| b.goto(&back).is_ok());
        if !moved {
            self.browser = None;
            return;
        }
        self.touch();
    }
}

/* ------------------------------------------------------- undo recipes */

/// The stable locator of a field, for an undo recipe that must find the same
/// element again rather than the first one with the same label.
fn field_loc(hit: &Value) -> Value {
    let has_p = hit.get("p").map(|v| !v.is_null()).unwrap_or(false);
    let has_m = hit.get("m").and_then(Value::as_str).is_some();
    json!({
        "f": hit.get("f"),
        "p": if has_p { hit.get("p").cloned().unwrap_or(Value::Null) } else { Value::Null },
        "m": if has_m { hit.get("m").cloned().unwrap_or(Value::Null) } else { Value::Null },
        "name": hit.get("name").cloned().unwrap_or(Value::Null),
        "role": hit.get("role").cloned().unwrap_or(Value::Null),
        "ident": hit.get("ident").cloned().unwrap_or(Value::Null),
    })
}

/// Refuse to restore through a path that now points at another control (for
/// example after a re-render moved a different field into the same position).
fn verify_identity(undo: &Value, live: &Value) -> Result<()> {
    let Some(loc) = undo.get("loc") else { return Ok(()) };
    let want_ident = loc.get("ident").filter(|v| v.is_object());
    let got_ident = live.get("ident").filter(|v| v.is_object());
    if let (Some(want), Some(got)) = (want_ident, got_ident) {
        for field in ["role", "tag", "type", "name"] {
            let a = want.get(field).and_then(Value::as_str).unwrap_or("");
            let b = got.get(field).and_then(Value::as_str).unwrap_or("");
            // An unlabeled control has no stable name; its role, tag and type
            // still have to match.
            if field == "name" && a.is_empty() && b.is_empty() {
                continue;
            }
            if a != b {
                return Err(AppError::new(
                    "not_found",
                    format!("the field could not be confirmed at that position ({field}: \"{b}\" instead of \"{a}\"); refusing to overwrite it"),
                ));
            }
        }
        return Ok(());
    }
    let Some(expected) = loc.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()) else { return Ok(()) };
    let actual = live.get("name").and_then(Value::as_str).unwrap_or("");
    if actual != expected {
        return Err(AppError::new(
            "not_found",
            format!("the field at that position is now \"{actual}\" instead of \"{expected}\"; refusing to overwrite it"),
        ));
    }
    Ok(())
}

/// Where an undo recipe's field lives: the recorded locator when there is one,
/// otherwise the visible label from older recipes.
fn undo_target(undo: &Value, name: &str) -> Value {
    if let Some(loc) = undo.get("loc") {
        let has_p = loc.get("p").map(|v| !v.is_null()).unwrap_or(false);
        let has_m = loc.get("m").and_then(Value::as_str).is_some();
        if has_p || has_m {
            return json!({ "f": loc.get("f"), "p": loc.get("p"), "m": loc.get("m") });
        }
    }
    json!({ "text": name })
}

/// Refuse to overwrite a field that no longer holds what the original action
/// left there: the page moved on, or the wrong field has the same label.
fn verify_after(kind: &str, live: &Value, undo: &Value) -> Result<()> {
    match kind {
        "text" | "selected" => {
            let expected = undo.get("after").and_then(Value::as_str).unwrap_or("");
            let actual = live.get("value").and_then(Value::as_str).unwrap_or("");
            if actual != expected {
                return Err(AppError::new(
                    "stale_target",
                    format!("the field now holds \"{actual}\" rather than \"{expected}\"; refusing to overwrite it"),
                ));
            }
        }
        "checked" => {
            if let Some(expected) = undo.get("after").and_then(Value::as_bool) {
                let actual = live.get("checked").and_then(Value::as_bool).unwrap_or(false);
                if actual != expected {
                    return Err(AppError::new(
                        "stale_target",
                        format!(
                            "the box is now {} instead of {}; refusing to change it",
                            if actual { "checked" } else { "unchecked" },
                            if expected { "checked" } else { "unchecked" }
                        ),
                    ));
                }
            }
        }
        _ => {}
    }
    Ok(())
}

fn undo_location(left: &str, reached: &str) -> Value {
    json!({ "kind": "location", "before": left, "after": reached })
}

fn undo_text(name: &str, before: &str, after: &str) -> Value {
    json!({ "kind": "text", "name": name, "before": before, "after": after })
}

fn undo_selected(name: &str, before: &str, after: &str) -> Value {
    json!({ "kind": "selected", "name": name, "before": before, "after": after })
}

/// A group of checkboxes is undone as a group: each one's recipe is swapped.
fn undo_checked_many(items: Option<&Value>) -> Value {
    let swapped: Vec<Value> = items
        .and_then(Value::as_array)
        .map(|items| items.iter().cloned().map(swap_around).collect())
        .unwrap_or_default();
    json!({ "kind": "checked_many", "items": swapped })
}

fn undo_checked(name: &str, before: bool, after: bool) -> Value {
    json!({ "kind": "checked", "name": name, "before": before, "after": after })
}

/// The recipe for the opposite of a change: what it put back becomes what a
/// revert of it must put back.
fn swap_around(item: Value) -> Value {
    let mut swapped = item.clone();
    swapped["before"] = item.get("after").cloned().unwrap_or(Value::Null);
    swapped["after"] = item.get("before").cloned().unwrap_or(Value::Null);
    swapped
}

/// Reopening a page drops whatever was typed on the current one and not
/// saved, so the result says that it happened.
fn reopened_note(reopened: bool, summary: &str) -> String {
    if reopened {
        format!("{summary}. The page was reopened, so entries on it that were not saved were lost")
    } else {
        summary.to_string()
    }
}

fn undo_page_name(url: &str) -> String {
    url.trim_start_matches("https://").trim_start_matches("http://").to_string()
}

/// Two addresses are the same page when their paths match, whatever query or
/// fragment each carries: a filter typed on a list page stays on that page.
fn same_page(a: &str, b: &str) -> bool {
    let path = |url: &str| url.split(['?', '#']).next().unwrap_or("").to_string();
    !a.is_empty() && !b.is_empty() && path(a) == path(b)
}

fn is_mutating(tool: &str) -> bool {
    matches!(
        tool,
        "goto" | "click" | "type" | "select" | "key" | "scroll" | "upload" | "check" | "check_many"
            | "next_page" | "click_at" | "revert"
    )
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn absolute_url(store: &str, path: &str) -> String {
    if path.starts_with("http") {
        return path.to_string();
    }
    format!("{}{}{}", store, if path.starts_with('/') { "" } else { "/" }, path)
}

/// Render a page scan the way an agent reads it: a header, then refs, then text.
pub fn format_page(page: &Value, mode: &str) -> String {
    let mut out = String::new();
    let title = page.get("title").and_then(Value::as_str).unwrap_or("BigCommerce");
    let section = page.get("section").and_then(Value::as_str).unwrap_or("");
    let sub = page.get("page").and_then(Value::as_str).unwrap_or("");
    let url = page.get("url").and_then(Value::as_str).unwrap_or("");
    out.push_str(&format!(
        "# {title} : {}{}\n{url}\n",
        if section.is_empty() { "unknown" } else { section },
        if sub.is_empty() { String::new() } else { format!(" / {sub}") }
    ));
    if let Some(frames) = page.get("frames").and_then(Value::as_array) {
        let inner: Vec<String> = frames
            .iter()
            .filter(|f| f.get("depth").and_then(Value::as_u64).unwrap_or(0) > 0)
            .map(|f| {
                f.get("url")
                    .and_then(Value::as_str)
                    .filter(|u| !u.is_empty())
                    .or_else(|| f.get("label").and_then(Value::as_str))
                    .unwrap_or("frame")
                    .to_string()
            })
            .collect();
        if !inner.is_empty() {
            out.push_str(&format!("content frame: {}\n", inner.join(", ")));
        }
    }
    if let Some(heads) = page.get("headings").and_then(Value::as_array) {
        let hs: Vec<&str> = heads.iter().filter_map(|h| h.get("text").and_then(Value::as_str)).collect();
        if !hs.is_empty() {
            out.push_str(&format!("headings: {}\n", hs.join(" | ")));
        }
    }
    if mode != "text" {
        // Fields first: in a long listing a small model loses the one textbox
        // it needs among hundreds of links.
        let fields: Vec<String> = page
            .get("elements")
            .and_then(Value::as_array)
            .map(|els| {
                els.iter()
                    .filter(|e| {
                        e.get("role").and_then(Value::as_str) == Some("textbox")
                    })
                    .map(|e| {
                        format!(
                            "{}  {} \"{}\"",
                            e.get("ref").and_then(Value::as_u64).unwrap_or(0),
                            e.get("role").and_then(Value::as_str).unwrap_or(""),
                            e.get("name").and_then(Value::as_str).unwrap_or("")
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        if !fields.is_empty() {
            out.push_str(&format!("text fields: {}\n", fields.join(" | ")));
        }
        out.push_str("\nelements (ref role \"name\" [state]):\n");
        for e in page.get("elements").and_then(Value::as_array).cloned().unwrap_or_default() {
            let st = e
                .get("state")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(","))
                .unwrap_or_default();
            let href = e.get("href").and_then(Value::as_str).map(|h| format!(" -> {h}")).unwrap_or_default();
            out.push_str(&format!(
                "{}  {} \"{}\"{}{}\n",
                e.get("ref").and_then(Value::as_u64).unwrap_or(0),
                e.get("role").and_then(Value::as_str).unwrap_or(""),
                e.get("name").and_then(Value::as_str).unwrap_or(""),
                if st.is_empty() { String::new() } else { format!(" [{st}]") },
                href
            ));
        }
        if page.get("truncated").and_then(Value::as_bool).unwrap_or(false) {
            out.push_str("... truncated; raise max or use bc_query\n");
        }
    }
    if mode != "elements"
        && let Some(text) = page.get("text").and_then(Value::as_str)
            && !text.is_empty() {
                out.push_str("\n--- page text ---\n");
                out.push_str(text);
                out.push('\n');
            }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filter_query_does_not_make_a_list_a_different_page() {
        assert!(same_page("https://s.test/manage/products", "https://s.test/manage/products?keyword=terrarium"));
        assert!(same_page("https://s.test/manage/products?keyword=terrarium#top", "https://s.test/manage/products"));
    }

    #[test]
    fn another_path_or_an_unknown_page_is_not_the_same_page() {
        assert!(!same_page("https://s.test/manage/products", "https://s.test/manage/orders"));
        assert!(!same_page("https://s.test/manage/products", ""));
        assert!(!same_page("", ""));
    }

    #[test]
    fn a_group_of_checkboxes_is_undone_as_a_group_with_each_one_swapped() {
        let items = json!([{ "name": "a", "before": false, "after": true }, { "name": "b", "before": true, "after": false }]);
        assert_eq!(
            undo_checked_many(Some(&items)),
            json!({ "kind": "checked_many", "items": [{ "name": "a", "before": true, "after": false }, { "name": "b", "before": false, "after": true }] })
        );
        assert_eq!(undo_checked_many(None), json!({ "kind": "checked_many", "items": [] }));
    }

    #[test]
    fn the_opposite_of_a_change_swaps_what_it_replaced_with_what_it_left() {
        let item = json!({ "name": "visible", "before": false, "after": true });
        assert_eq!(swap_around(item), json!({ "name": "visible", "before": true, "after": false }));
    }

    #[test]
    fn absolute_url_respects_slashes() {
        let store = "https://s.mybigcommerce.com";
        assert_eq!(absolute_url(store, "/manage/products"), "https://s.mybigcommerce.com/manage/products");
        assert_eq!(absolute_url(store, "manage/products"), "https://s.mybigcommerce.com/manage/products");
        assert_eq!(absolute_url(store, "https://x.test/a"), "https://x.test/a");
    }

    #[test]
    fn page_rendering_lists_refs_state_and_text() {
        let page = json!({
            "url": "https://s.mybigcommerce.com/manage/products",
            "title": "",
            "section": "products",
            "page": "add",
            "frames": [
                { "depth": 0, "label": "top", "url": "https://s.mybigcommerce.com/manage/products" },
                { "depth": 1, "label": "content-iframe", "url": "https://s.mybigcommerce.com/admin/index.php?ToDo=viewProducts" }
            ],
            "headings": [{ "text": "Add product" }],
            "elements": [
                { "ref": 0, "role": "textbox", "name": "Product Name *", "state": ["required"] },
                { "ref": 1, "role": "link", "name": "Add", "state": [], "href": "/manage/products/add" }
            ],
            "text": "Add product body",
            "truncated": false
        });
        let out = format_page(&page, "full");
        assert!(out.contains("products / add"), "{out}");
        assert!(out.contains("ToDo=viewProducts"), "{out}");
        assert!(out.contains("0  textbox \"Product Name *\" [required]"), "{out}");
        assert!(out.contains("-> /manage/products/add"), "{out}");
        assert!(out.contains("Add product body"), "{out}");
    }

    #[test]
    fn elements_only_mode_hides_the_text() {
        let page = json!({ "url": "", "section": "orders", "frames": [], "elements": [], "text": "should not appear" });
        assert!(!format_page(&page, "elements").contains("should not appear"));
    }
}

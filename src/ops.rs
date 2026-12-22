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
        if self.session.is_some() {
            self.browser()?;
            return Ok(());
        }
        let mut browser = Browser::open(&self.cfg.profile, self.cfg.headless)?;
        let session = match session::read_pointer().filter(|p| {
            p.dir.exists() && now_ms().saturating_sub(p.started_ms) < self.cfg.session_max_age_ms
        }) {
            Some(pointer) => {
                let s = Session::attach(pointer.dir)?;
                self.refs = s
                    .load_refs()
                    .into_iter()
                    .filter_map(|r| {
                        Some(RefItem {
                            f: r.get("f")?.as_u64()?,
                            p: r.get("p").cloned().unwrap_or(Value::Null),
                            m: r.get("m").and_then(Value::as_str).map(str::to_string),
                        })
                    })
                    .collect();
                s
            }
            None => {
                let label = std::env::var("BC_SESSION_LABEL").unwrap_or_else(|_| "run".to_string());
                let s = Session::create(&label)?;
                session::write_pointer(&s.dir)?;
                s
            }
        };
        if !self.cfg.no_record {
            browser.start_screencast(&session.dir.join("frames"))?;
        }
        self.browser = Some(browser);
        self.session = Some(session);
        // A fresh browser opens on about:blank: resume the last page instead of
        // reporting an empty tab as "where am I". A caller that is about to
        // navigate anyway skips it, or the two navigations race.
        if resume_last_page
            && let Some(url) = session::load_last_url() {
                self.browser()?.goto(&url)?;
            }
        self.touch();
        Ok(())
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

    fn shot(&mut self, label: &str) -> Option<String> {
        let session = self.session.as_ref()?;
        let name = format!("{:03}-{}.png", session.next_seq(), session::slugify(label));
        let file = session.dir.join("steps").join(&name);
        self.browser().ok()?.screenshot(&file).ok()?;
        Some(format!("steps/{name}"))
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
        let started = Instant::now();
        let mut outcome = f(self);
        // A long sweep can outlive its browser. Start a clean one and try the
        // step again rather than recording a crash as a missing feature.
        if let Err(err) = &outcome
            && matches!(err.code.as_str(), "browser_closed" | "browser_timeout" | "browser_io" | "cdp_error") {
                self.browser = None;
                if self.ready(!matches!(tool, "goto")).is_ok() {
                    outcome = f(self);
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
                let shot = if is_mutating(tool) { self.shot(&label) } else { None };
                self.record(tool, args, label, started, false, None, Some(err.to_string()), shot, calls, None, None);
                return Err(err);
            }
        };
        let (undo, reverts, summary) = out
            .as_object_mut()
            .map(|obj| {
                let summary = obj.remove("__summary").and_then(|v| v.as_str().map(str::to_string));
                let undo = obj.remove("__undo");
                let reverts = obj.remove("__reverts").and_then(|v| v.as_u64());
                (undo, reverts, summary)
            })
            .unwrap_or((None, None, None));
        let shot = if is_mutating(tool) { self.shot(&label) } else { None };
        self.record(tool, args, label, started, true, summary, None, shot, calls, undo, reverts);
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
    ) {
        let section = self.where_am_i();
        let url = self.last.url.clone();
        let Some(session) = self.session.as_mut() else { return };
        let _ = session.event(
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
        );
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

    pub fn login(&mut self, action: &str) -> Result<Value> {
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
                    self.browser()?;
                }
                Ok(json!({ "signedIn": signed, "headless": self.cfg.headless, "detail": detail }))
            }
            "restart" => {
                if let Some(mut b) = self.browser.take() {
                    b.shutdown();
                }
                let killed = crate::browser::stop_profile_browsers(&self.cfg.profile);
                self.browser()?;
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
            let sig_before = ops.browser()?.sig().ok();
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
            ops.refs = elements
                .iter()
                .filter_map(|e| {
                    Some(RefItem {
                        f: e.get("f")?.as_u64()?,
                        p: e.get("p").cloned().unwrap_or(Value::Null),
                        m: e.get("m").and_then(Value::as_str).map(str::to_string),
                    })
                })
                .collect();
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
                let persisted: Vec<Value> =
                    ops.refs.iter().map(|r| json!({ "f": r.f, "p": r.p, "m": r.m })).collect();
                let _ = session.save_refs(&persisted);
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
            while started.elapsed().as_millis() < timeout_ms as u128 {
                let browser = ops.browser()?;
                let hit = if let Some(sel) = selector {
                    browser
                        .op("query", json!({ "selector": sel, "limit": 1 }))
                        .map(|r| r.as_array().map(|a| !a.is_empty()).unwrap_or(false))
                        .unwrap_or(false)
                } else if let Some(t) = text {
                    browser
                        .op("find", json!({ "text": t }))
                        .map(|r| r.as_array().map(|a| !a.is_empty()).unwrap_or(false))
                        .unwrap_or(false)
                } else if let Some(u) = url {
                    browser
                        .sig()
                        .map(|s| s.get("urls").and_then(Value::as_str).unwrap_or("").contains(u))
                        .unwrap_or(false)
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
        if let Ok(sig) = self.browser().and_then(|b| b.sig()) {
            let n = sig.get("n").and_then(Value::as_u64).unwrap_or(0);
            let len = sig.get("len").and_then(Value::as_u64).unwrap_or(0);
            let urls = sig.get("urls").and_then(Value::as_str).unwrap_or("");
            if format!("{n}|{len}|{urls}") != saved {
                return Err(AppError::new(
                    "stale_ref",
                    "the page changed since the last bc_page scan; call bc_page again for fresh refs".to_string(),
                ));
            }
        }
        if let Some(hit) = self.refs.get(idx) {
            return Ok(json!({ "f": hit.f, "p": hit.p, "m": hit.m }));
        }
        if let Some(hit) = self.session.as_ref().and_then(|s| s.load_refs().get(idx).cloned()) {
            return Ok(json!({ "f": hit.get("f"), "p": hit.get("p"), "m": hit.get("m") }));
        }
        Err(AppError::new(
            "stale_ref",
            format!("ref {idx} is not in the last page scan. Call bc_page again; refs expire when the page changes."),
        ))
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
            let (name, before, after) = ops.type_value(&target, value, submit)?;
            Ok(json!({
                "field": name,
                "typed": value,
                "value": after,
                "submitted": submit,
                "__undo": undo_text(&name, &before, &after),
                "__summary": format!("typed into \"{name}\"{}", if submit { " and pressed Enter" } else { "" }),
            }))
        })
    }

    /// Put text into a field and report the field's name, what it held before
    /// and what it holds now. `target` is what `locate` or `seek` takes.
    fn type_value(&mut self, target: &Value, value: &str, submit: bool) -> Result<(String, String, String)> {
        let hit = self.find_field(target)?;
        let name = hit.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        if hit.get("typeable").and_then(Value::as_bool) == Some(false) {
            return Err(AppError::new(
                "not_a_field",
                format!("\"{name}\" is a {}; target a text field instead", hit.get("role").and_then(Value::as_str).unwrap_or("control")),
            ));
        }
        let before = hit.get("value").and_then(Value::as_str).unwrap_or("").to_string();
        let x = hit.get("x").and_then(Value::as_i64).unwrap_or(-1);
        let y = hit.get("y").and_then(Value::as_i64).unwrap_or(-1);
        let concrete = if hit.get("p").is_some() || hit.get("m").and_then(Value::as_str).is_some() {
            json!({ "f": hit.get("f"), "p": hit.get("p"), "m": hit.get("m") })
        } else {
            target.clone()
        };
        {
            let browser = self.browser()?;
            let focused = hit.get("p").is_some()
                && browser
                    .op("focus", json!({ "f": hit.get("f"), "p": hit.get("p"), "m": hit.get("m") }))
                    .map(|v| v.get("ok").and_then(Value::as_bool) == Some(true))
                    .unwrap_or(false);
            if !focused {
                browser.click_point(x, y)?;
            }
            let _ = browser.op("clearField", json!({ "f": hit.get("f"), "p": hit.get("p") }));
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
        Ok((name, before, after))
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
            let (name, before, after) = ops.set_selected(&target, value)?;
            Ok(json!({
                "selected": value,
                "value": after,
                "__undo": undo_selected(&name, &before, &after),
                "__summary": format!("selected \"{value}\""),
            }))
        })
    }

    /// Set a select's value and report its name, the value before and the value now.
    fn set_selected(&mut self, target: &Value, value: &str) -> Result<(String, String, String)> {
        let hit = self.find_field(target)?;
        let name = hit.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        let before = hit.get("value").and_then(Value::as_str).unwrap_or("").to_string();
        let result = self.browser()?.op(
            "setValue",
            json!({ "f": hit.get("f"), "p": hit.get("p"), "value": value }),
        )?;
        self.browser()?.settle(8000);
        let after = result.get("value").and_then(Value::as_str).unwrap_or("").to_string();
        Ok((name, before, after))
    }

    pub fn check(&mut self, ref_: Option<&Value>, selector: Option<&str>, text: Option<&str>, state: Option<bool>) -> Result<Value> {
        let args = json!({ "ref": ref_, "selector": selector, "text": text, "state": state });
        let label = format!("check {} {:?}", text.or(selector).unwrap_or("ref"), state);
        self.trace("check", args, label, |ops| {
            let target = match ref_ {
                Some(r) => ops.resolve_ref(r)?,
                None => json!({ "selector": selector, "text": text }),
            };
            let (name, before, after) = ops.set_checked(&target, state)?;
            Ok(json!({
                "field": name,
                "checked": after,
                "__undo": undo_checked(&name, before, after),
                "__summary": format!("{} \"{name}\"", if after { "checked" } else { "unchecked" }),
            }))
        })
    }

    /// Set one checkbox or radio and report its name, its state before and its state now.
    fn set_checked(&mut self, target: &Value, state: Option<bool>) -> Result<(String, bool, bool)> {
        let hit = self.find_field(target)?;
        let before = hit.get("checked").and_then(Value::as_bool).unwrap_or(false);
        let node = if target.get("p").is_some() { target } else { &hit };
        let mut set = json!({ "f": node.get("f"), "p": node.get("p") });
        if let Some(want) = state {
            set["checked"] = json!(want);
        }
        let result = self.browser()?.op("setChecked", set)?;
        let name = result.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        let after = result.get("checked").and_then(Value::as_bool).unwrap_or(false);
        Ok((name, before, after))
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
            let mut undo: Vec<Value> = Vec::new();
            for item in was.get("values").and_then(Value::as_array).into_iter().flatten() {
                let name = item.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                if on.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
                    undo.push(undo_checked(&name, item.get("checked").and_then(Value::as_bool).unwrap_or(false), true));
                } else {
                    undo.push(undo_checked(&name, item.get("checked").and_then(Value::as_bool).unwrap_or(false), false));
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
            let page = line.get("url").and_then(Value::as_str).unwrap_or("").to_string();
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
        let target = json!({ "text": name });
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
                let (found, now, restored) = self.type_value(&target, &before, false)?;
                Ok((undo_text(&found, &now, &restored), reopened_note(reopened, &format!("put the earlier text back in \"{found}\"")), reopened))
            }
            "checked" => {
                let reopened = self.return_to(page)?;
                let before = undo.get("before").and_then(Value::as_bool).unwrap_or(false);
                let (found, now, restored) = self.set_checked(&target, Some(before))?;
                Ok((undo_checked(&found, now, restored), reopened_note(reopened, &format!("{} \"{found}\"", if restored { "checked" } else { "unchecked" })), reopened))
            }
            "selected" => {
                let reopened = self.return_to(page)?;
                let before = undo.get("before").and_then(Value::as_str).unwrap_or("").to_string();
                let (found, now, restored) = self.set_selected(&target, &before)?;
                Ok((undo_selected(&found, &now, &restored), reopened_note(reopened, &format!("put the earlier choice back in \"{found}\"")), reopened))
            }
            "checked_many" => {
                let reopened = self.return_to(page)?;
                let mut on: Vec<String> = Vec::new();
                let mut off: Vec<String> = Vec::new();
                let mut count = 0;
                for item in undo.get("items").and_then(Value::as_array).into_iter().flatten() {
                    let label = item.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                    if label.is_empty() {
                        continue;
                    }
                    count += 1;
                    if item.get("before").and_then(Value::as_bool).unwrap_or(false) {
                        on.push(label);
                    } else {
                        off.push(label);
                    }
                }
                self.browser()?.op("setCheckedMany", json!({ "on": on, "off": off }))?;
                let undone = undo_checked_many(undo.get("items"));
                Ok((undone, reopened_note(reopened, &format!("put back {count} checkboxes")), reopened))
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
            let before = ops.browser_rows().unwrap_or(0);
            let names: &[&str] = if direction == "prev" { &["Previous", "Prev", "«"] } else { &["Next", "Next page", "»"] };
            let mut clicked = None;
            for name in names {
                if let Ok(hit) = ops.browser()?.op("seek", json!({ "text": name }))
                    && hit.get("ok").and_then(Value::as_bool) == Some(true) {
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
            let after = ops.browser_rows().unwrap_or(0);
            Ok(json!({
                "turned": true,
                "control": control,
                "rowsBefore": before,
                "rowsAfter": after,
                "__summary": format!("turned the page with {control}: {before} to {after} rows"),
            }))
        })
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
            let node = if target.get("p").is_some() {
                target
            } else {
                json!({ "f": hit.get("f"), "p": hit.get("p") })
            };
            ops.browser()?.set_file(node, path)?;
            let value = ops
                .browser()?
                .op("locate", json!({ "f": hit.get("f"), "p": hit.get("p") }))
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
            let session = ops.session.as_ref().ok_or_else(|| AppError::new("no_session", "no run open"))?;
            let name = format!("{:03}-{}.png", session.next_seq(), session::slugify(label));
            let file = session.dir.join("steps").join(name);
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
            "store": map.get("store"),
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
        config::save_store(url)?;
        self.cfg.store_url = url.trim_end_matches('/').to_string();
        Ok(json!({ "storeUrl": self.cfg.store_url }))
    }
}

/* ------------------------------------------------------- undo recipes */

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

//! MCP over stdio: newline-delimited JSON-RPC 2.0, the transport every local
//! harness speaks (Claude Code, OpenCode, Cursor). Hand-rolled on purpose: the
//! surface this server needs is small and stable, and one fewer moving part is
//! one fewer thing that breaks a harness.

use std::io::{self, BufRead, Write};

use serde_json::{Value, json};

use crate::error::{AppError, Result};
use crate::ops::{AdminOps, format_page};

const PROTOCOL: &str = "2025-06-18";

pub fn serve(mut ops: AdminOps) -> Result<()> {
    let stdin = io::stdin();
    let mut out = io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let Some(reply) = handle(&mut ops, &msg) else { continue };
        let _ = writeln!(out, "{reply}");
        let _ = out.flush();
    }
    Ok(())
}

fn handle(ops: &mut AdminOps, msg: &Value) -> Option<Value> {
    let method = msg.get("method").and_then(Value::as_str)?;
    let id = msg.get("id").cloned();
    let params = msg.get("params").cloned().unwrap_or(json!({}));
    // Notifications carry no id and take no reply.
    let id = id?;
    let result = match method {
        "initialize" => {
            let requested = params.get("protocolVersion").and_then(Value::as_str).unwrap_or(PROTOCOL);
            // Repeat the client's version only when it is the one implemented.
            let protocol = if requested == PROTOCOL { requested } else { PROTOCOL };
            Ok(json!({
                "protocolVersion": protocol,
                "capabilities": {
                    "tools": { "listChanged": false },
                    "resources": { "subscribe": false, "listChanged": false },
                },
                "serverInfo": { "name": "bigcommerce-manager", "version": env!("CARGO_PKG_VERSION") },
                "instructions": INSTRUCTIONS,
            }))
        }
        "ping" => Ok(json!({})),
        "logging/setLevel" => Ok(json!({})),
        "prompts/list" => Ok(json!({ "prompts": [] })),
        "tools/list" => Ok(json!({ "tools": tools() })),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            match call(ops, name, &args) {
                Ok(text) => Ok(json!({ "content": [{ "type": "text", "text": text }] })),
                Err(err) => Ok(json!({
                    "content": [{ "type": "text", "text": err.to_string() }],
                    "isError": true,
                })),
            }
        }
        "resources/list" => Ok(json!({ "resources": resources() })),
        "resources/read" => read_resource(ops, params.get("uri").and_then(Value::as_str).unwrap_or("")),
        _ => {
            return Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("unknown method {method}") },
            }));
        }
    };
    Some(match result {
        Ok(v) => json!({ "jsonrpc": "2.0", "id": id, "result": v }),
        Err(err) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32603, "message": err.to_string() } }),
    })
}

fn call(ops: &mut AdminOps, name: &str, a: &Value) -> Result<String> {
    let text = |v: Value| Ok(pretty(&v));
    match name {
        "bc_status" => text(ops.status()?),
        "bc_login" => text(ops.login(opt_str(a, "action").unwrap_or("status"))?),
        "bc_open" => text(ops.open(opt_str(a, "path"))?),
        "bc_goto" => text(ops.goto(need_str(a, "path")?)?),
        "bc_page" => {
            let mode = opt_str(a, "mode").unwrap_or("full");
            let page = ops.page(
                mode,
                opt_u64(a, "max").unwrap_or(200) as u32,
                opt_u64(a, "limit").unwrap_or(5000) as u32,
            )?;
            Ok(format_page(&page, mode))
        }
        "bc_click" => text(ops.click(a.get("ref"), opt_str(a, "selector"), opt_str(a, "text"))?),
        "bc_type" => text(ops.type_into(
            a.get("ref"),
            opt_str(a, "selector"),
            opt_str(a, "text"),
            need_str(a, "value")?,
            a.get("submit").and_then(Value::as_bool).unwrap_or(false),
        )?),
        "bc_select" => text(ops.select(a.get("ref"), opt_str(a, "selector"), opt_str(a, "text"), need_str(a, "value")?)?),
        "bc_check" => text(ops.check(
            a.get("ref"),
            opt_str(a, "selector"),
            opt_str(a, "text"),
            a.get("checked").and_then(Value::as_bool),
        )?),
        "bc_check_many" => {
            let list = |k: &str| -> Vec<String> {
                a.get(k)
                    .and_then(Value::as_array)
                    .map(|v| v.iter().filter_map(Value::as_str).map(str::to_string).collect())
                    .unwrap_or_default()
            };
            text(ops.check_many(&list("on"), &list("off"))?)
        }
        "bc_next_page" => text(ops.next_page(opt_str(a, "direction").unwrap_or("next"))?),
        "bc_upload" => text(ops.upload(
            a.get("ref"),
            opt_str(a, "selector"),
            opt_str(a, "text"),
            need_str(a, "path")?,
        )?),
        "bc_key" => text(ops.key(need_str(a, "combo")?)?),
        "bc_scroll" => text(ops.scroll(
            opt_str(a, "direction").unwrap_or("down"),
            a.get("amount").and_then(Value::as_i64),
        )?),
        "bc_wait" => text(ops.wait(
            opt_str(a, "selector"),
            opt_str(a, "text"),
            opt_str(a, "url"),
            a.get("gone").and_then(Value::as_bool).unwrap_or(false),
            opt_u64(a, "timeoutMs").unwrap_or(10_000),
        )?),
        "bc_query" => text(ops.query(need_str(a, "selector")?, opt_u64(a, "limit").unwrap_or(50) as u32)?),
        "bc_find" => text(ops.find(need_str(a, "text")?)?),
        "bc_read" => {
            let r = ops.read(opt_u64(a, "limit").unwrap_or(10_000) as u32)?;
            Ok(r.get("text").and_then(Value::as_str).unwrap_or("").to_string())
        }
        "bc_click_at" => text(ops.click_at(
            need_u64(a, "x")? as i64,
            need_u64(a, "y")? as i64,
        )?),
        "bc_screenshot" => text(ops.screenshot(opt_str(a, "label").unwrap_or("shot"))?),
        "bc_session" => text(ops.control(opt_str(a, "action").unwrap_or("status"), opt_str(a, "label"))?),
        "bc_revert" => text(ops.revert(a.get("seq").and_then(Value::as_u64).ok_or_else(|| AppError::new("bad_request", "missing required argument \"seq\""))?)?),
        "bc_nav" => text(ops.nav(opt_str(a, "query"))?),
        "bc_access" => {
            let r = ops.access(opt_str(a, "role"));
            let mut text = r.get("markdown").and_then(Value::as_str).unwrap_or("").to_string();
            if let Some(note) = r.get("note").and_then(Value::as_str) {
                text.push_str("\n\n");
                text.push_str(note);
            }
            Ok(text)
        }
        "bc_config" => {
            if let Some(store) = opt_str(a, "store") {
                ops.save_store(store)?;
            }
            Ok(pretty(&ops.config().to_json()))
        }
        other => Err(AppError::new("unknown_tool", format!("unknown tool {other}"))),
    }
}

fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string())
}

fn need_str<'a>(a: &'a Value, key: &str) -> Result<&'a str> {
    a.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| AppError::new("bad_request", format!("missing required argument \"{key}\"")))
}

fn opt_str<'a>(a: &'a Value, key: &str) -> Option<&'a str> {
    a.get(key).and_then(Value::as_str).filter(|s| !s.is_empty())
}

fn need_u64(a: &Value, key: &str) -> Result<u64> {
    a.get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| AppError::new("bad_request", format!("missing required argument \"{key}\"")))
}

fn opt_u64(a: &Value, key: &str) -> Option<u64> {
    a.get(key).and_then(Value::as_u64)
}

const INSTRUCTIONS: &str = "Drives the BigCommerce control panel in a headless Chrome owned by this server, using a persistent profile that is already signed in to the store. Start with bc_status, then bc_page to read the screen as numbered elements, then act by ref. Refs expire whenever the page changes, so take a fresh bc_page after each action. If the profile is not signed in, bc_login opens a visible window once so the human can sign in. Every call is written to an audit log and recorded to a video; bc_session stop finalises both and returns their paths. bc_nav lists control panel sections and routes, bc_access explains what each staff role may do. Confirm with the human before anything that changes production data: publishing, deleting, charging, emailing.";

fn resources() -> Value {
    json!([
        { "uri": "bc://navmap", "name": "navmap", "title": "Control panel map",
          "description": "Sections, routes and page notes for the BigCommerce control panel.",
          "mimeType": "application/json" },
        { "uri": "bc://access-control", "name": "access-control", "title": "Role access matrix",
          "description": "What each staff role can reach and change, and how it is enforced.",
          "mimeType": "text/markdown" },
    ])
}

fn read_resource(ops: &AdminOps, uri: &str) -> Result<Value> {
    match uri {
        "bc://navmap" => {
            let map = pretty(&ops.nav(None)?);
            Ok(json!({ "contents": [{ "uri": uri, "mimeType": "application/json", "text": map }] }))
        }
        "bc://access-control" => Ok(json!({
            "contents": [{ "uri": uri, "mimeType": "text/markdown", "text": ops.access(None)["markdown"] }]
        })),
        other => Err(AppError::new("not_found", format!("unknown resource {other}"))),
    }
}

fn tools() -> Value {
    json!([
        {
            "name": "bc_status",
            "title": "Where am I",
            "description": "Report the store, the browser (headless, profile path), the current control panel section and the audit run. Call this first.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": true, "openWorldHint": true }
        },
        {
            "name": "bc_login",
            "title": "Sign in once",
            "description": "The persistent Chrome profile is signed in once, by a human. open: relaunch the browser with a visible window at the store login so you can sign in. done: verify the sign in, close the window and return to headless. restart: stop the profile's browser and start a clean headless one. status: report whether the profile is signed in.",
            "inputSchema": { "type": "object", "properties": {
                "action": { "type": "string", "enum": ["status", "open", "done", "restart"] }
            } },
            "annotations": { "openWorldHint": true }
        },
        {
            "name": "bc_open",
            "title": "Open the control panel",
            "description": "Go to the control panel, optionally at a path such as /manage/products.",
            "inputSchema": { "type": "object", "properties": { "path": { "type": "string", "description": "control panel path, e.g. /manage/products" } } },
            "annotations": { "openWorldHint": true }
        },
        {
            "name": "bc_goto",
            "title": "Go to a control panel page",
            "description": "Navigate to a path such as /manage/orders or /manage/products/categories. Prefer this over clicking through menus: one audited step instead of five.",
            "inputSchema": { "type": "object", "properties": { "path": { "type": "string" } }, "required": ["path"] },
            "annotations": { "openWorldHint": true }
        },
        {
            "name": "bc_page",
            "title": "Read the screen",
            "description": "Read the current page as numbered elements plus visible text, including content inside the control panel iframe. Refs from this call are what bc_click, bc_type and bc_select accept; they expire when the page changes.",
            "inputSchema": { "type": "object", "properties": {
                "mode": { "type": "string", "enum": ["full", "elements", "text"], "description": "elements: refs only, text: prose only, full: both (default)" },
                "max": { "type": "integer", "minimum": 1, "maximum": 600, "description": "maximum elements to list (default 200)" },
                "limit": { "type": "integer", "minimum": 0, "maximum": 40000, "description": "maximum characters of page text (default 5000)" }
            } },
            "annotations": { "readOnlyHint": true, "openWorldHint": true }
        },
        {
            "name": "bc_click",
            "title": "Click",
            "description": "Click an element by ref from the last bc_page, by CSS selector, or by visible text. Sends a real mouse press at the element centre and waits for the page to settle.",
            "inputSchema": { "type": "object", "properties": {
                "ref": { "type": "integer", "minimum": 0, "description": "element ref from the last bc_page" },
                "selector": { "type": "string", "description": "CSS selector, searched across the content frame" },
                "text": { "type": "string", "description": "visible text of the element" }
            } },
            "annotations": { "openWorldHint": true, "destructiveHint": true }
        },
        {
            "name": "bc_type",
            "title": "Type into a field",
            "description": "Focus a field by ref, selector or visible label, replace its contents, optionally press Enter. With no ref, selector or label it types into the field you last clicked. Reports the value the page ended up with, so a controlled input that ignored the keystrokes is visible immediately.",
            "inputSchema": { "type": "object", "properties": {
                "ref": { "type": "integer", "minimum": 0 },
                "selector": { "type": "string" },
                "text": { "type": "string", "description": "visible label of the field" },
                "value": { "type": "string", "description": "text to enter, replacing the field contents" },
                "submit": { "type": "boolean", "description": "press Enter after typing" }
            }, "required": ["value"] },
            "annotations": { "openWorldHint": true }
        },
        {
            "name": "bc_select",
            "title": "Choose a select option",
            "description": "Set a select by option text or value, and report what the page ended up with.",
            "inputSchema": { "type": "object", "properties": {
                "ref": { "type": "integer", "minimum": 0 },
                "selector": { "type": "string" },
                "text": { "type": "string", "description": "visible label of the select" },
                "value": { "type": "string" }
            }, "required": ["value"] },
            "annotations": { "openWorldHint": true }
        },
        {
            "name": "bc_upload",
            "title": "Attach a file",
            "description": "Put a local file on a file input by ref, selector or visible label, then report what the field shows. The only action a page cannot perform itself, and the one that used to need a person at the keyboard.",
            "inputSchema": { "type": "object", "properties": {
                "ref": { "type": "integer", "minimum": 0 },
                "selector": { "type": "string" },
                "text": { "type": "string", "description": "visible label of the file input" },
                "path": { "type": "string", "description": "absolute path to the file" }
            }, "required": ["path"] },
            "annotations": { "openWorldHint": true, "destructiveHint": true }
        },
        {
            "name": "bc_check",
            "title": "Check a box",
            "description": "Check or uncheck a checkbox or radio by ref, selector or visible label, through the element's own click so the page reacts, and report the state it ended in.",
            "inputSchema": { "type": "object", "properties": {
                "ref": { "type": "integer", "minimum": 0 },
                "selector": { "type": "string" },
                "text": { "type": "string", "description": "visible label" },
                "checked": { "type": "boolean", "description": "desired state; omitted means toggle" }
            } },
            "annotations": { "openWorldHint": true }
        },
        {
            "name": "bc_check_many",
            "title": "Set many checkboxes",
            "description": "Set a whole group of labelled checkboxes in one pass: the ones in on checked, the ones in off cleared. Built for permission grids, where a round trip per checkbox drifts as the list re-renders. Reports what changed, what refused, and any label it could not find.",
            "inputSchema": { "type": "object", "properties": {
                "on": { "type": "array", "items": { "type": "string" } },
                "off": { "type": "array", "items": { "type": "string" } }
            } },
            "annotations": { "openWorldHint": true }
        },
        {
            "name": "bc_next_page",
            "title": "Turn the page",
            "description": "Click the next or previous control of a paginated list and report the row count before and after. The way to cover a list deeper than one screen.",
            "inputSchema": { "type": "object", "properties": {
                "direction": { "type": "string", "enum": ["next", "prev"] }
            } },
            "annotations": { "openWorldHint": true }
        },
        {
            "name": "bc_key",
            "title": "Press a key",
            "description": "Send a key press to the focused element: Enter, Escape, Tab, Shift+Tab, Meta+a.",
            "inputSchema": { "type": "object", "properties": { "combo": { "type": "string" } }, "required": ["combo"] },
            "annotations": { "openWorldHint": true }
        },
        {
            "name": "bc_scroll",
            "title": "Scroll",
            "description": "Scroll the content inside the control panel frame.",
            "inputSchema": { "type": "object", "properties": {
                "direction": { "type": "string", "enum": ["up", "down", "top", "bottom"] },
                "amount": { "type": "integer", "minimum": 50, "maximum": 10000 }
            } },
            "annotations": { "openWorldHint": true }
        },
        {
            "name": "bc_wait",
            "title": "Wait for something",
            "description": "Wait until a selector, some visible text or part of a URL appears across all frames, or disappears with gone. Use it instead of guessing sleep durations.",
            "inputSchema": { "type": "object", "properties": {
                "selector": { "type": "string" },
                "text": { "type": "string" },
                "url": { "type": "string" },
                "gone": { "type": "boolean" },
                "timeoutMs": { "type": "integer", "minimum": 250, "maximum": 60000 }
            } },
            "annotations": { "readOnlyHint": true, "openWorldHint": true }
        },
        {
            "name": "bc_query",
            "title": "Query rows",
            "description": "Read a list or table as structured rows (text, href, value, checked) with one CSS selector, across the control panel frames. Cheaper and more precise than reading a long page as text.",
            "inputSchema": { "type": "object", "properties": {
                "selector": { "type": "string", "description": "e.g. table tbody tr" },
                "limit": { "type": "integer", "minimum": 1, "maximum": 300 }
            }, "required": ["selector"] },
            "annotations": { "readOnlyHint": true, "openWorldHint": true }
        },
        {
            "name": "bc_find",
            "title": "Find text",
            "description": "Locate visible text and return the element that contains it, for a follow-up click.",
            "inputSchema": { "type": "object", "properties": { "text": { "type": "string" } }, "required": ["text"] },
            "annotations": { "readOnlyHint": true, "openWorldHint": true }
        },
        {
            "name": "bc_read",
            "title": "Read page text",
            "description": "The visible text of the control panel content frame, for reading rather than acting.",
            "inputSchema": { "type": "object", "properties": { "limit": { "type": "integer", "minimum": 200, "maximum": 40000 } } },
            "annotations": { "readOnlyHint": true, "openWorldHint": true }
        },
        {
            "name": "bc_click_at",
            "title": "Click a point",
            "description": "Click viewport coordinates. The escape hatch for anything the DOM cannot reach: a modal in a closed shadow root, a canvas control, a plugin portal. Take a screenshot first to find the point.",
            "inputSchema": { "type": "object", "properties": {
                "x": { "type": "integer", "minimum": 0 },
                "y": { "type": "integer", "minimum": 0 }
            }, "required": ["x", "y"] },
            "annotations": { "openWorldHint": true, "destructiveHint": true }
        },
        {
            "name": "bc_screenshot",
            "title": "Screenshot",
            "description": "Save a screenshot of the current page into the run folder and return its path.",
            "inputSchema": { "type": "object", "properties": { "label": { "type": "string" } } },
            "annotations": { "readOnlyHint": true, "openWorldHint": true }
        },
        {
            "name": "bc_session",
            "title": "Audit run",
            "description": "Control the audit run. status: where the log and recording are, with recent steps. log: the last 50 audited steps. stop: build the video (mp4, real timings), the HTML report for a human and report.md for an agent, and return their paths. A run starts automatically on first use.",
            "inputSchema": { "type": "object", "properties": {
                "action": { "type": "string", "enum": ["status", "start", "stop", "log", "list"] },
                "label": { "type": "string" }
            } },
            "annotations": { "openWorldHint": true }
        },
        {
            "name": "bc_revert",
            "title": "Put back an action",
            "description": "Put back what an earlier action of this run replaced: text typed into a field, a checkbox or radio state, a select choice, a set of checkboxes, or the page the run was on before a navigation. Give the action's seq from bc_session log. The revert can be reverted in turn, which applies the original action again. It puts values back on the page. It does not undo anything a click or Enter already saved, sent or deleted.",
            "inputSchema": {
                "type": "object",
                "properties": { "seq": { "type": "integer", "description": "the seq of the action to put back, from bc_session log" } },
                "required": ["seq"]
            },
            "annotations": { "openWorldHint": true }
        },
        {
            "name": "bc_nav",
            "title": "Control panel map",
            "description": "The control panel sections, their routes and what lives on each page. Use it to plan a path instead of exploring menus. Optionally filter by words such as shipping or categories.",
            "inputSchema": { "type": "object", "properties": { "query": { "type": "string" } } },
            "annotations": { "readOnlyHint": true }
        },
        {
            "name": "bc_access",
            "title": "Access control for a role",
            "description": "What a staff role (store owner, administrator, custom role) can see and do, and which paths are gated. Answers would this user be allowed to do this before the UI is driven.",
            "inputSchema": { "type": "object", "properties": { "role": { "type": "string" } } },
            "annotations": { "readOnlyHint": true }
        },
        {
            "name": "bc_config",
            "title": "Configure the store",
            "description": "Show or set the store URL this server drives. Persists to ~/.config/bigcommerce-manager/config.json.",
            "inputSchema": { "type": "object", "properties": { "store": { "type": "string" } } },
            "annotations": {}
        }
    ])
}

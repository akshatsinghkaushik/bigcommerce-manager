//! Putting actions back on the real control panel, through the manager's MCP
//! server in one process. A run of separate command line calls does not keep
//! what was typed on the page, so these speak to one process the way the
//! desktop app does. Needs a profile that is already signed in, so they only
//! run with BC_E2E=1. They type into a list's filter and move between pages.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{json, Value};

struct Mcp {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Mcp {
    fn start() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_bigcommerce-manager"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start the manager");
        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = BufReader::new(child.stdout.take().expect("piped stdout"));
        let mut mcp = Mcp { child, stdin, stdout };
        mcp.rpc(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "revert-test", "version": "1" } }}));
        mcp.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized", "params": {} }));
        mcp
    }

    fn send(&mut self, message: Value) {
        writeln!(self.stdin, "{message}").expect("write to the manager");
        self.stdin.flush().expect("flush the manager");
    }

    fn rpc(&mut self, message: Value) -> Value {
        self.send(message);
        loop {
            let mut line = String::new();
            if self.stdout.read_line(&mut line).expect("read from the manager") == 0 {
                panic!("the manager exited");
            }
            if let Ok(reply) = serde_json::from_str::<Value>(line.trim())
                && reply.get("id") == Some(&json!(1))
            {
                // A top-level JSON-RPC error is a failed call, not a success
                // with a missing result. Surface it through the same isError
                // path a tool failure uses.
                if let Some(err) = reply.get("error") {
                    return json!({
                        "isError": true,
                        "content": [{ "type": "text", "text": err.to_string() }],
                    });
                }
                return reply.get("result").cloned().unwrap_or(Value::Null);
            }
        }
    }

    /// Call a tool and return whether it worked and what it said.
    fn call(&mut self, name: &str, args: Value) -> (bool, String) {
        let result = self.rpc(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": args } }));
        let text = result.pointer("/content/0/text").and_then(Value::as_str).unwrap_or("").to_string();
        (result.get("isError").and_then(Value::as_bool) != Some(true), text)
    }

    fn recorded(&mut self) -> Vec<Value> {
        let (_, log) = self.call("bc_session", json!({ "action": "log" }));
        let value: Value = serde_json::from_str(log.trim()).expect("the log is JSON");
        value.get("lines").and_then(Value::as_array).cloned().expect("the log has lines")
    }

    fn newest(&mut self, tool: &str, needle: &str) -> u64 {
        self.recorded()
            .iter()
            .filter(|line| line.get("tool").and_then(Value::as_str) == Some(tool) && line["args"].to_string().contains(needle))
            .filter_map(|line| line.get("seq").and_then(Value::as_u64))
            .max()
            .unwrap_or_else(|| panic!("no {tool} action mentioning {needle} was recorded"))
    }

    /// The current value of the list's filter field, read from a page scan.
    fn filter_value(&mut self) -> Result<String, String> {
        let (ok, page) = self.call("bc_page", json!({ "mode": "elements" }));
        if !ok {
            return Err(page);
        }
        let line = page
            .lines()
            .find(|line| {
                let text = line.trim_start();
                text.starts_with(|c: char| c.is_ascii_digit())
                    && text.contains("textbox")
                    && text.contains("\"Filter by Keyword\"")
            })
            .ok_or_else(|| "no \"Filter by Keyword\" field on the page".to_string())?;
        let value = line.find("value=").map(|i| &line[i + 6..]).unwrap_or("");
        Ok(value.split(']').next().unwrap_or("").to_string())
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn enabled() -> bool {
    std::env::var("BC_E2E").as_deref() == Ok("1")
}

fn mcp() -> Mcp {
    let mut mcp = Mcp::start();
    assert!(mcp.call("bc_open", json!({ "path": "/manage/products" })).0);
    mcp
}

#[test]
fn typed_text_is_put_back_and_can_be_applied_again() {
    if !enabled() {
        eprintln!("skipped: set BC_E2E=1 with a signed-in store to run this");
        return;
    }
    let mut mcp = mcp();
    let original = mcp.filter_value().expect("the filter value before typing");
    let (ok, typed) = mcp.call("bc_type", json!({ "text": "Filter by Keyword", "value": "zz-revert-probe" }));
    assert!(ok, "typing the filter failed: {typed}");
    assert_eq!(
        mcp.filter_value().expect("the filter after typing"),
        "zz-revert-probe",
        "the filter did not take the text"
    );
    let typed = mcp.newest("type", "zz-revert-probe");

    let (ok, put_back) = mcp.call("bc_revert", json!({ "seq": typed }));
    assert!(ok, "putting the text back failed: {put_back}");
    let after = mcp.filter_value().expect("the filter after the revert");
    assert_eq!(after, original, "the filter did not return to its earlier value");

    let put_back = mcp.newest("revert", &typed.to_string());
    let (ok, applied) = mcp.call("bc_revert", json!({ "seq": put_back }));
    assert!(ok, "applying the text again failed: {applied}");
    assert_eq!(
        mcp.filter_value().expect("the filter after re-applying"),
        "zz-revert-probe",
        "the text did not come back"
    );

    let (ok, refused) = mcp.call("bc_revert", json!({ "seq": typed }));
    assert!(!ok && refused.contains("not_the_newest"), "the original should point at its newest action: {refused}");
}

#[test]
fn a_page_change_is_put_back_and_a_click_is_not() {
    if !enabled() {
        return;
    }
    let mut mcp = mcp();
    assert!(mcp.call("bc_goto", json!({ "path": "/manage/orders" })).0);
    assert!(mcp.call("bc_goto", json!({ "path": "/manage/products" })).0);
    let moved = mcp.newest("goto", "/manage/products");
    let (ok, put_back) = mcp.call("bc_revert", json!({ "seq": moved }));
    assert!(ok, "going back failed: {put_back}");
    let (_, status) = mcp.call("bc_status", json!({}));
    assert!(status.contains("\"section\": \"orders\""), "the run is not back on orders: {status}");

    assert!(mcp.call("bc_goto", json!({ "path": "/manage/products" })).0);
    let (ok, clicked) = mcp.call("bc_click", json!({ "selector": "a[href*=\"ng-add-edit-products\"]" }));
    assert!(ok, "click Add failed: {clicked}");
    let clicked = mcp.newest("click", "ng-add-edit-products");
    let (ok, refused) = mcp.call("bc_revert", json!({ "seq": clicked }));
    assert!(!ok && refused.contains("not_revertible"), "a click should refuse: {refused}");
    let (ok, unknown) = mcp.call("bc_revert", json!({ "seq": 999_999 }));
    assert!(!ok && unknown.contains("not in this run"), "an unknown action should be refused: {unknown}");
}

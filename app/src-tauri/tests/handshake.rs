//! The app's contract with the manager binary: one process, tools listed, a real
//! call answered. Runs only when BC_E2E=1, because it drives the store.
#[path = "../src/main.rs"]
mod app;
use app::mcp;

use std::path::PathBuf;


fn binary() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/release/bigcommerce-manager")
}

#[test]
fn the_manager_answers_a_tool_call() {
    if std::env::var("BC_E2E").as_deref() != Ok("1") {
        eprintln!("skipped: set BC_E2E=1 with a signed-in store");
        return;
    }
    let mut mcp = mcp::Mcp::start(&binary()).expect("the manager should start");
    let tools = mcp.tools().expect("tools/list should answer");
    assert!(tools.iter().any(|t| t.get("name").and_then(|v| v.as_str()) == Some("bc_page")));
    let status = mcp.call("bc_status", serde_json::json!({})).expect("bc_status should answer");
    assert!(status.contains("store"), "status should name the store: {status}");
}

#[test]
fn a_bad_tool_name_is_reported_not_fatal() {
    if std::env::var("BC_E2E").as_deref() != Ok("1") {
        return;
    }
    let mut mcp = mcp::Mcp::start(&binary()).expect("the manager should start");
    let error = mcp.call("bc_nope", serde_json::json!({})).expect_err("an unknown tool should error");
    assert!(error.contains("unknown_tool"), "{error}");
    let tools = mcp.tools().expect("the manager should still answer after an unknown tool");
    assert!(tools.iter().any(|t| t.get("name").and_then(|v| v.as_str()) == Some("bc_page")), "the manager is still usable after an unknown tool");
}

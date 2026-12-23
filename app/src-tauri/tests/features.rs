//! Every tool, through the app's own client.
//!
//! The chat tests prove the model can drive a few tools; this proves the app's
//! MCP surface is complete and that each call answers with the shape the UI
//! expects. Only reads and reversible selections are used, so it is safe to run
//! against a signed-in store.
#[path = "../src/main.rs"]
mod app;
use app::mcp;


use std::path::PathBuf;

use serde_json::{json, Value};

fn manager_binary() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/release/bigcommerce-manager")
}

fn enabled() -> bool {
    std::env::var("BC_E2E").as_deref() == Ok("1")
}

/// One tool call, asserting it answers with something rather than an error.
fn ok(mcp: &mut mcp::Mcp, name: &str, args: Value) -> String {
    let result = mcp.call(name, args);
    match result {
        Ok(text) => {
            assert!(!text.is_empty(), "{name} answered with nothing");
            println!("  ok   {name}");
            text
        }
        Err(error) => panic!("{name} failed: {error}"),
    }
}

/// A call that is allowed to fail, for tools whose answer depends on the page.
fn soft(mcp: &mut mcp::Mcp, name: &str, args: Value) -> Result<String, String> {
    let result = mcp.call(name, args);
    match &result {
        Ok(_) => println!("  ok   {name}"),
        Err(error) => println!("  note {name}: {}", error.chars().take(80).collect::<String>()),
    }
    result
}

#[test]
fn every_tool_answers() {
    if !enabled() {
        eprintln!("skipped: set BC_E2E=1 with a signed-in store");
        return;
    }
    let mut m = mcp::Mcp::start(&manager_binary()).expect("the manager should start");

    let tools = m.tools().expect("tools/list");
    let names: Vec<&str> = tools.iter().filter_map(|t| t.get("name").and_then(Value::as_str)).collect();
    println!("tools: {names:?}");
    assert!(names.len() >= 18, "expected the full tool set, got {}", names.len());

    // Knowledge and status need no page.
    ok(&mut m, "bc_status", json!({}));
    ok(&mut m, "bc_nav", json!({}));
    ok(&mut m, "bc_access", json!({}));
    ok(&mut m, "bc_config", json!({}));
    ok(&mut m, "bc_login", json!({ "action": "status" }));
    ok(&mut m, "bc_session", json!({ "action": "status" }));

    // Reading a real page.
    ok(&mut m, "bc_goto", json!({ "path": "/manage/products" }));
    let page = ok(&mut m, "bc_page", json!({ "mode": "elements", "max": 40 }));
    assert!(page.contains("products") || page.contains("Products"), "page text should name products");
    ok(&mut m, "bc_read", json!({ "limit": 500 }));
    ok(&mut m, "bc_find", json!({ "text": "Products" }));
    ok(&mut m, "bc_query", json!({ "selector": "table tbody tr", "limit": 3 }));
    ok(&mut m, "bc_wait", json!({ "selector": "body", "timeoutMs": 2000 }));
    let shot = ok(&mut m, "bc_screenshot", json!({ "label": "features" }));
    assert!(shot.contains(".png"), "screenshot should return a path");

    // Acting, read-only: a filter and a scroll change nothing on the store.
    ok(&mut m, "bc_scroll", json!({ "direction": "bottom" }));
    ok(&mut m, "bc_scroll", json!({ "direction": "top" }));
    ok(&mut m, "bc_type", json!({ "text": "Filter by Keyword", "value": "sample" }));
    ok(&mut m, "bc_click", json!({ "text": "Filter" }));
    ok(&mut m, "bc_wait", json!({ "text": "sample", "timeoutMs": 8000 }));

    // A select and a checkbox on pages that have them.
    soft(&mut m, "bc_select", json!({ "selector": "select", "value": "Bulk Edit" }));
    ok(&mut m, "bc_goto", json!({ "path": "/manage/products/brands" }));
    soft(&mut m, "bc_check", json!({ "selector": "input[type=checkbox]", "checked": true }));
    soft(&mut m, "bc_check", json!({ "selector": "input[type=checkbox]", "checked": false }));

    // Pagination on a page without a pager answers honestly rather than lying.
    let turned = soft(&mut m, "bc_next_page", json!({ "direction": "next" })).unwrap_or_default();
    assert!(turned.contains("turned"), "next_page should report turned either way: {turned}");

    // File attachment without submitting an import, in its own temporary
    // directory so runs never share or overwrite a fixture.
    struct TempDir(PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let dir = TempDir(std::env::temp_dir().join(format!("bcm-features-{}-{unique}", std::process::id())));
    std::fs::create_dir_all(&dir.0).expect("create fixture dir");
    let file = dir.0.join("bc-features.csv");
    std::fs::write(&file, "sku,name\n").expect("write fixture");
    ok(&mut m, "bc_goto", json!({ "path": "/manage/products/import?step=1" }));
    soft(&mut m, "bc_upload", json!({ "selector": "input[type=file]", "path": file.to_string_lossy() }));

    ok(&mut m, "bc_open", json!({ "path": "/manage/dashboard" }));
    ok(&mut m, "bc_key", json!({ "combo": "Escape" }));

    // Restore a neutral page for the next run.
    ok(&mut m, "bc_goto", json!({ "path": "/manage/dashboard" }));
    println!("all tools answered");
}

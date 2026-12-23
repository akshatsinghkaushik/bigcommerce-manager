//! Live end-to-end test: drives the real control panel in headless Chrome.
//!
//! Needs a profile that is already signed in, so it only runs when BC_E2E=1 is
//! set. It reads and navigates; it never saves, publishes or deletes anything.

use std::process::Command;

fn op(args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_bigcommerce-manager"))
        .args(args)
        .output()
        .expect("run the binary");
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    (out.status.success(), if stdout.trim().is_empty() { stderr } else { stdout })
}

/// Every test drives the same Chrome profile, so run them one at a time.
static BROWSER: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn enabled() -> bool {
    std::env::var("BC_E2E").as_deref() == Ok("1")
}

#[test]
fn drives_the_control_panel() {
    let _browser = BROWSER.lock().unwrap_or_else(|e| e.into_inner());
    if !enabled() {
        eprintln!("skipped: set BC_E2E=1 with a signed-in store to run this");
        return;
    }

    let (ok, status) = op(&["status"]);
    assert!(ok, "status failed: {status}");
    assert!(status.contains("\"section\""), "status has no section: {status}");

    let (ok, _) = op(&["goto", "/manage/products"]);
    assert!(ok, "goto products failed");

    let (ok, page) = op(&["page", "--mode", "elements", "--max", "150"]);
    assert!(ok, "page failed: {page}");
    assert!(page.contains("All products"), "product page did not render: {page}");

    // Read the list as rows: the legacy products grid is a table.
    let (ok, rows) = op(&["query", "table tbody tr", "--limit", "5"]);
    assert!(ok, "query failed: {rows}");
    assert!(rows.contains("\"tag\": \"tr\""), "no table rows on the products page: {rows}");

    // Click into Add without saving anything, and prove the click landed.
    let (ok, clicked) = op(&["click", "--selector", "a[href*=\"ng-add-edit-products\"]"]);
    assert!(ok, "click Add failed: {clicked}");
    let (ok, page) = op(&["page", "--mode", "elements", "--max", "60"]);
    assert!(ok, "page after click failed");
    assert!(page.contains("Product Name"), "add product form did not open: {page}");
}

#[test]
fn attaches_a_file_to_a_file_input() {
    let _browser = BROWSER.lock().unwrap_or_else(|e| e.into_inner());
    if !enabled() {
        return;
    }
    let csv = std::env::temp_dir().join("bc-mcp-upload-test.csv");
    std::fs::write(&csv, "sku,name\n").expect("write fixture");
    let (ok, _) = op(&["goto", "/manage/products/import?step=1"]);
    assert!(ok, "goto import failed");
    let (ok, out) = op(&["upload", &csv.to_string_lossy(), "--selector", "input[type=file]"]);
    assert!(ok, "upload failed: {out}");
    // Chrome reports the attached file as a fakepath value on the input.
    assert!(out.contains("fakepath") || out.contains("bc-mcp-upload-test"), "upload did not take: {out}");
    let _ = std::fs::remove_file(&csv);
}

#[test]
fn stale_refs_are_reported_not_guessed() {
    let _browser = BROWSER.lock().unwrap_or_else(|e| e.into_inner());
    if !enabled() {
        return;
    }
    let (ok, out) = op(&["click", "--ref", "999"]);
    assert!(!ok, "a ref outside the last scan must fail");
    assert!(out.contains("stale_ref"), "expected stale_ref, got: {out}");
}

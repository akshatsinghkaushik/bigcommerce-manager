//! One real chat turn: the model is given the manager's tools and has to use
//! them. Runs only with BC_E2E=1, a running llama-server and a signed-in store,
//! because it drives the control panel for real.

#[path = "../src/main.rs"]
mod app;
use app::{agent, live, mcp, models};

use std::path::PathBuf;

fn manager_binary() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/release/bigcommerce-manager")
}

fn enabled() -> bool {
    std::env::var("BC_E2E").as_deref() == Ok("1")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_model_uses_the_tools() {
    if !enabled() {
        eprintln!("skipped: set BC_E2E=1 with llama-server running and a signed-in store");
        return;
    }
    let manager = mcp::Manager::new(manager_binary());
    let mut history = Vec::new();
    let (reply, steps) = agent::run_turn(&manager, &models::ChatTarget::llama(), &mut history, "Where am I? Use bc_status and tell me the store and section.", &agent::Turn::default(), &std::sync::atomic::AtomicBool::new(false), None)
        .await
        .expect("the turn should complete");
    assert!(!steps.is_empty(), "the model should have called at least one tool");
    assert!(
        steps.iter().any(|s| s.tool == "bc_status" || s.tool == "bc_page"),
        "expected a status or page read, got {:?}",
        steps.iter().map(|s| &s.tool).collect::<Vec<_>>()
    );
    assert!(!reply.trim().is_empty(), "the model should answer in words");
    eprintln!("reply: {reply}");
    eprintln!("steps: {}", agent::describe(&steps));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_model_completes_a_multi_step_action() {
    if !enabled() {
        return;
    }
    let manager = mcp::Manager::new(manager_binary());
    // The Chrome profile is shared between tests, so start every run on the
    // products list; otherwise the turn inherits whatever page the last test
    // left open and has no reason to navigate.
    let mut setup = mcp::Mcp::start(&manager_binary()).expect("the manager should start");
    setup
        .call("bc_goto", serde_json::json!({ "path": "/manage/products" }))
        .expect("setup should reach the products list");
    drop(setup);
    let mut history = Vec::new();
    let (reply, steps) = agent::run_turn(
        &manager,
        &models::ChatTarget::llama(),
        &mut history,
        // Not "sample": every product in this store is named "[Sample] ...", so
        // that filter is already true of the unfiltered list and the model can
        // answer by reading alone. Terrarium appears on only two products.
        "Go to the products list, set the keyword filter to terrarium, apply it, and tell me which products remain. Do not change any product.",
        &agent::Turn::default(),
        &std::sync::atomic::AtomicBool::new(false),
        None,
    )
    .await
    .expect("the turn should complete");
    let tools: Vec<&str> = steps.iter().map(|s| s.tool.as_str()).collect();
    eprintln!("steps: {tools:?}");
    for s in &steps {
        eprintln!(
            "  {} {} {} {}",
            s.tool,
            s.args,
            if s.ok { "ok" } else { "FAILED" },
            s.summary.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect::<String>()
        );
    }
    eprintln!("reply: {reply}");
    assert!(tools.contains(&"bc_goto") || tools.contains(&"bc_page"), "should have navigated or read");
    // Typing into the filter is the only way to produce the filtered list, so a
    // read-only turn cannot pass this any more.
    assert!(
        tools.contains(&"bc_type"),
        "should have typed the filter, got {tools:?}"
    );
    assert!(
        !reply.to_lowercase().contains("no product"),
        "the answer contradicts itself: {reply}"
    );
    let lower = reply.to_lowercase();
    // The unfiltered list also contains both Orbit Terrarium rows, so naming
    // them proves nothing. The filtered page holds exactly those two, so the
    // answer must say two and must not carry any other product.
    assert!(
        !lower.contains("smith journal") && !lower.contains("dustpan"),
        "the answer lists unfiltered rows: {reply}"
    );
    assert!(
        lower
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| w == "2" || w == "two"),
        "the answer should state the filtered count of 2: {reply}"
    );
    assert!(
        reply.to_lowercase().contains("orbit terrarium - large")
            && reply.to_lowercase().contains("orbit terrarium - small"),
        "the answer should name both filtered products: {reply}"
    );
    assert!(steps.iter().all(|s| s.tool.starts_with("bc_")), "only manager tools are allowed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_model_reads_another_section() {
    // A second, different task: navigate to a section and read it. The filter
    // turn proves acting; this proves the model is not tuned to one page.
    if !enabled() {
        return;
    }
    let manager = mcp::Manager::new(manager_binary());
    let mut history = Vec::new();
    let (reply, steps) = agent::run_turn(
        &manager,
        &models::ChatTarget::llama(),
        &mut history,
        "Open the customers list and tell me what the page is called.",
        &agent::Turn::default(),
        &std::sync::atomic::AtomicBool::new(false),
        None,
    )
    .await
    .expect("the turn should complete");
    let tools: Vec<&str> = steps.iter().map(|s| s.tool.as_str()).collect();
    eprintln!("steps: {tools:?}");
    eprintln!("reply: {reply}");
    assert!(
        tools.iter().any(|t| *t == "bc_goto" || *t == "bc_open"),
        "should have navigated, got {tools:?}"
    );
    assert!(
        reply.to_lowercase().contains("customer"),
        "the answer should name the page: {reply}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_model_finds_an_earlier_action_and_puts_it_back() {
    if !enabled() {
        return;
    }
    let manager = mcp::Manager::new(manager_binary());
    let mut setup = mcp::Mcp::start(&manager_binary()).expect("the manager should start");
    setup.call("bc_goto", serde_json::json!({ "path": "/manage/products" })).expect("setup should reach the products list");
    setup
        .call("bc_type", serde_json::json!({ "text": "Filter by Keyword", "value": "zz-put-back-probe" }))
        .expect("setup should type the filter");
    drop(setup);
    let mut history = Vec::new();
    let (reply, steps) = agent::run_turn(
        &manager,
        &models::ChatTarget::llama(),
        &mut history,
        "An earlier action of this run typed \"zz-put-back-probe\" into the keyword filter. Find that action in bc_session log and put it back with bc_revert, then read the page and say whether the filter is empty now.",
        &agent::Turn::default(),
        &std::sync::atomic::AtomicBool::new(false),
        None,
    )
    .await
    .expect("the turn should complete");
    let tools: Vec<&str> = steps.iter().map(|s| s.tool.as_str()).collect();
    eprintln!("steps: {tools:?}");
    eprintln!("reply: {reply}");
    let put_back = steps.iter().find(|s| s.tool == "bc_revert").expect("the model should have called bc_revert");
    assert!(put_back.ok, "bc_revert failed: {}", put_back.summary);
    assert!(!reply.to_lowercase().contains("not empty"), "the answer contradicts the page: {reply}");
}

#[test]
fn the_live_view_reads_the_current_run() {
    if !enabled() {
        return;
    }
    let state = live::state();
    // A run may not have started yet; what matters is that the shape is stable
    // and the app can render it without panicking.
    assert!(state.get("steps").is_some());
    assert!(state.get("counts").is_some());
}

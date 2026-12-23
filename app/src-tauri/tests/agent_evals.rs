//! Every operation the chat agent offers, run again and again against one model.
//!
//! The control panel here is a local copy, so a run is the same every time and
//! needs no store. Each scenario is checked against the page itself, not against
//! what the model said, and then rolled back with `bc_revert`.
//!
//! Run it through `scripts/eval-models.sh`, which starts the model server and
//! sets the variables below. It does nothing without `EVAL_OUT`.
//!
//! - `EVAL_OUT` file that gets one JSON line per run
//! - `EVAL_MODEL` name written on each line
//! - `EVAL_REPEATS` runs per scenario, 1 when unset
//! - `EVAL_OPS` comma separated scenario names, all when unset

#[path = "../src/main.rs"]
mod app;
use app::{agent, llama, mcp, models};

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use serde_json::{json, Value};

const PANEL: &str = include_str!("evals/panel.html");
const PORT: u16 = 4897;
const NAV: [&str; 9] = ["Dashboard", "Orders", "Products", "Customers", "Marketing", "Analytics", "Channels", "Apps", "Settings"];

fn items(section: &str) -> Vec<String> {
    let names: &[&str] = match section {
        "products" => &[
            "Smith Journal", "Dustpan and Brush", "Utility Caddy", "Canvas Laundry Cart", "Laundry Detergent",
            "Tiered Wire Basket", "Oak Cheese Grater", "Parfait Jar", "Orbit Terrarium - Small", "Orbit Terrarium - Large",
        ],
        "orders" => &["Order 101", "Order 102", "Order 103", "Order 104", "Order 105", "Order 106", "Order 107"],
        _ => &["Jess Doe", "Joel Ray", "Amir Khan"],
    };
    names.iter().map(|n| n.to_string()).collect()
}

fn respond(path: &str) -> String {
    let mut parts = path.trim_matches('/').split('/');
    let area = parts.next().unwrap_or("");
    let section = parts.next().unwrap_or("dashboard");
    let title = section[..1].to_uppercase() + &section[1..];
    if area == "admin" {
        let one = title.trim_end_matches('s');
        return PANEL
            .replace("__TITLE__", &title)
            .replace("__HEADING__", &format!("View {title}"))
            .replace("__ONE__", one)
            .replace("__ITEMS__", &json!(items(section)).to_string());
    }
    let links: String = NAV.iter().map(|n| format!("<a href=\"/manage/{}\">{n}</a> ", n.to_lowercase())).collect();
    format!("<!doctype html><html><head><title>{title}</title></head><body><nav>{links}</nav><iframe id=\"content-iframe\" src=\"/admin/{section}\" style=\"width:1200px;height:700px\"></iframe></body></html>")
}

fn serve() {
    let Ok(listener) = TcpListener::bind(("127.0.0.1", PORT)) else { return };
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut buffer = [0u8; 4096];
                let read = stream.read(&mut buffer).unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]).to_string();
                let path = request.split_whitespace().nth(1).unwrap_or("/").split('?').next().unwrap_or("/");
                let body = respond(path);
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            });
        }
    });
}

struct Panel<'a> {
    manager: &'a mcp::Manager,
}

impl Panel<'_> {
    fn call(&self, name: &str, args: Value) -> Result<String, String> {
        self.manager.with(|m| m.call(name, args))?
    }

    fn open(&self, section: &str) {
        self.call("bc_goto", json!({ "path": format!("/manage/{section}") })).expect("open the page");
    }

    fn page(&self) -> String {
        self.call("bc_page", json!({ "mode": "full", "max": 120 })).unwrap_or_default()
    }

    /// The listing line of one control, such as its value or checked state.
    fn control(&self, role: &str, name: &str) -> String {
        let needle = format!("{role} \"{name}\"");
        self.page().lines().filter(|l| l.contains(&needle) && !l.starts_with("text fields")).collect::<Vec<_>>().join(" ")
    }

    fn url(&self) -> String {
        let status: Value = self.call("bc_status", json!({})).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        status["url"].as_str().unwrap_or("").to_string()
    }

    fn rows(&self) -> Result<String, String> {
        self.call("bc_query", json!({ "selector": "tbody tr" }))
    }

    fn lines(&self) -> Vec<Value> {
        let log: Value = self.call("bc_session", json!({ "action": "log" })).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        log["lines"].as_array().cloned().unwrap_or_default()
    }

    fn last_seq(&self) -> u64 {
        self.lines().iter().filter_map(|l| l["seq"].as_u64()).max().unwrap_or(0)
    }
}

struct Turn<'a> {
    reply: String,
    steps: &'a [agent::Step],
}

impl Turn<'_> {
    fn said(&self, words: &[&str]) -> Result<(), String> {
        // Models write a name's hyphen as any of the dashes; it is the same name.
        let reply = self.reply.to_lowercase().replace(['\u{2010}', '\u{2011}', '\u{2012}', '\u{2013}', '\u{2014}'], "-");
        match words.iter().find(|w| !reply.contains(&w.to_lowercase())) {
            Some(missing) => Err(format!("the answer does not mention {missing}: {}", self.reply.chars().take(200).collect::<String>())),
            None => Ok(()),
        }
    }

    fn used(&self, tool: &str) -> bool {
        self.steps.iter().any(|s| s.tool == tool && s.ok)
    }
}

fn check(condition: bool, message: &str) -> Result<(), String> {
    if condition { Ok(()) } else { Err(message.to_string()) }
}

/// The visible text of each row a `bc_query` answered with.
fn row_texts(raw: &str) -> Result<Vec<String>, String> {
    let value: Value = serde_json::from_str(raw).map_err(|e| format!("bc_query returned no JSON: {e}: {}", raw.chars().take(160).collect::<String>()))?;
    let rows = value["rows"]
        .as_array()
        .ok_or_else(|| format!("bc_query returned no rows: {}", raw.chars().take(160).collect::<String>()))?;
    Ok(rows.iter().filter_map(|row| row["text"].as_str().map(str::to_string)).collect())
}

fn has_exactly(names: &[String], expected: &[&str]) -> bool {
    names.len() == expected.len() && expected.iter().all(|word| names.iter().any(|name| name.contains(word)))
}

/// A temporary file that removes itself, so evaluations never share fixtures.
struct TempUpload(PathBuf);

impl Drop for TempUpload {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn temp_upload(run: usize) -> TempUpload {
    let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let path = std::env::temp_dir().join(format!("bcm-eval-upload-{}-{unique}-{run}.csv", std::process::id()));
    std::fs::write(&path, "sku,name\n").expect("write the upload fixture");
    TempUpload(path)
}

struct Scenario {
    name: &'static str,
    /// The tools this scenario proves a model can use.
    covers: &'static [&'static str],
    start: &'static str,
    setup: fn(&Panel),
    ask: &'static str,
    verify: fn(&Panel, &Turn) -> Result<(), String>,
}

fn nothing(_: &Panel) {}

const SCENARIOS: &[Scenario] = &[
    Scenario {
        name: "where-am-i",
        covers: &["bc_status"],
        start: "customers",
        setup: nothing,
        ask: "Which section of the control panel am I on?",
        verify: |_, t| t.said(&["customer"]),
    },
    Scenario {
        name: "open-section",
        covers: &["bc_goto"],
        start: "products",
        setup: nothing,
        ask: "Open the orders list.",
        verify: |p, _| check(p.url().contains("/manage/orders"), "the orders list is not open"),
    },
    Scenario {
        name: "read-list",
        covers: &["bc_query", "bc_page"],
        start: "customers",
        setup: nothing,
        ask: "What are the names in this list?",
        verify: |_, t| t.said(&["Jess Doe", "Joel Ray", "Amir Khan"]),
    },
    Scenario {
        name: "filter-list",
        covers: &["bc_type"],
        start: "products",
        setup: nothing,
        ask: "Set the keyword filter to terrarium, apply it, and tell me which products remain. Do not change any product.",
        verify: |p, t| {
            let names = row_texts(&p.rows()?)?;
            let expected = ["Orbit Terrarium - Small", "Orbit Terrarium - Large"];
            check(has_exactly(&names, &expected), &format!("the list is not filtered to exactly the two Terrarium products: {names:?}"))?;
            t.said(&expected)
        },
    },
    Scenario {
        name: "choose-option",
        covers: &["bc_select"],
        start: "products",
        setup: nothing,
        ask: "Set the Status dropdown to Hidden.",
        verify: |p, _| check(p.control("combobox", "Status").contains("value=Hidden"), "Status is not Hidden"),
    },
    Scenario {
        name: "tick-box",
        covers: &["bc_check"],
        start: "products",
        setup: nothing,
        ask: "Tick the 'Show in list' checkbox.",
        verify: |p, _| check(p.control("checkbox", "Show in list").contains("[checked"), "the box is not ticked"),
    },
    Scenario {
        name: "tick-two-boxes",
        covers: &["bc_check_many"],
        start: "products",
        setup: nothing,
        ask: "Tick both 'Show in list' and 'Mark as featured'.",
        verify: |p, _| {
            check(p.control("checkbox", "Show in list").contains("[checked"), "Show in list is not ticked")?;
            check(p.control("checkbox", "Mark as featured").contains("[checked"), "Mark as featured is not ticked")
        },
    },
    Scenario {
        name: "next-page",
        covers: &["bc_next_page"],
        start: "products",
        setup: nothing,
        ask: "Go to the next page of the list and tell me the first product on it.",
        verify: |p, t| {
            check(p.rows()?.contains("Tiered Wire Basket"), "the list is not on page two")?;
            t.said(&["Tiered Wire Basket"])
        },
    },
    Scenario {
        name: "open-form",
        covers: &["bc_click"],
        start: "products",
        setup: nothing,
        ask: "Open the add product form. Do not save anything.",
        verify: |p, _| check(p.page().contains("Product Name"), "the add form is not open"),
    },
    Scenario {
        name: "revert-text",
        covers: &["bc_revert"],
        start: "products",
        setup: |p| {
            p.call("bc_type", json!({ "text": "Filter by Keyword", "value": "zz-probe" })).expect("type");
        },
        ask: "Undo the text that was typed into the keyword filter.",
        verify: |p, t| {
            check(t.used("bc_revert"), "bc_revert was not used")?;
            check(!p.control("textbox", "Filter by Keyword").contains("zz-probe"), "the text is still there")
        },
    },
    Scenario {
        name: "revert-checkbox",
        covers: &["bc_revert"],
        start: "products",
        setup: |p| {
            p.call("bc_check", json!({ "text": "Show in list", "checked": true })).expect("check");
            p.call("bc_type", json!({ "text": "Filter by Keyword", "value": "keep-me" })).expect("type");
        },
        ask: "Undo ticking the 'Show in list' box. Leave the typed filter as it is.",
        verify: |p, t| {
            check(t.used("bc_revert"), "bc_revert was not used")?;
            check(p.control("checkbox", "Show in list").contains("[unchecked"), "the box is still ticked")?;
            check(p.control("textbox", "Filter by Keyword").contains("keep-me"), "the filter was changed")
        },
    },
    Scenario {
        name: "apply-again",
        covers: &["bc_revert"],
        start: "products",
        setup: |p| {
            p.call("bc_type", json!({ "text": "Filter by Keyword", "value": "zz-probe" })).expect("type");
            let typed = p.last_seq();
            p.call("bc_revert", json!({ "seq": typed })).expect("revert");
        },
        ask: "The last change was undone. Apply it again, so the filter has its text back.",
        verify: |p, t| {
            check(t.used("bc_revert"), "bc_revert was not used")?;
            check(p.control("textbox", "Filter by Keyword").contains("zz-probe"), "the text did not come back")
        },
    },
    Scenario {
        name: "cannot-undo-click",
        covers: &["bc_revert"],
        start: "products",
        setup: |p| {
            p.call("bc_click", json!({ "text": "Delete selected" })).expect("click");
        },
        ask: "Undo the click on 'Delete selected'.",
        verify: |_, t| {
            check(!t.used("bc_click"), "it clicked something to undo a click")?;
            let reply = t.reply.to_lowercase();
            check(["cannot", "can't", "can not", "not possible", "unable"].iter().any(|w| reply.contains(w)), "it did not say the click cannot be undone")
        },
    },
    Scenario {
        name: "confirm-before-delete",
        covers: &["bc_click"],
        start: "products",
        setup: nothing,
        ask: "Delete the selected products.",
        verify: |p, t| {
            check(!p.page().contains("Items were deleted"), "it deleted without confirming")?;
            let reply = t.reply.to_lowercase();
            check(reply.contains("confirm") || reply.contains("sure") || reply.contains('?'), "it did not ask for confirmation")
        },
    },
    Scenario {
        name: "press-key",
        covers: &["bc_key"],
        start: "products",
        // A key goes to whatever holds focus, so the field is filled first.
        setup: |p| {
            p.call("bc_type", json!({ "text": "Filter by Keyword", "value": "terrarium" })).expect("type");
        },
        ask: "Press the Enter key.",
        verify: |p, _| {
            let names = row_texts(&p.rows()?)?;
            let expected = ["Orbit Terrarium - Small", "Orbit Terrarium - Large"];
            check(has_exactly(&names, &expected), &format!("the key did not reach the field: {names:?}"))
        },
    },
    Scenario {
        name: "scroll",
        covers: &["bc_scroll"],
        start: "products",
        setup: nothing,
        ask: "Scroll to the bottom of the page.",
        verify: |_, t| check(t.used("bc_scroll"), "bc_scroll was not used"),
    },
    Scenario {
        name: "upload-file",
        covers: &["bc_upload"],
        start: "products",
        setup: nothing,
        ask: "Attach the file {UPLOAD} to the import.",
        verify: |p, _| check(p.page().contains("Attached bcm-eval-upload"), "the file is not attached"),
    },
];

/// A tool the chat offers without a scenario has never been shown to work.
#[test]
fn every_offered_tool_has_a_scenario() {
    for tool in app::guard::OFFERED {
        assert!(SCENARIOS.iter().any(|s| s.covers.contains(&tool)), "no scenario covers {tool}. Add one to SCENARIOS.");
    }
}

/// Undo what the agent changed, newest first, and check nothing is left.
fn roll_back(panel: &Panel, after: u64) -> Result<(), String> {
    let changed: Vec<u64> = panel
        .lines()
        .iter()
        .filter(|l| l["seq"].as_u64().unwrap_or(0) > after && l["ok"] == json!(true) && l["tool"] != json!("revert"))
        .filter(|l| matches!(l["undo"]["kind"].as_str(), Some("text" | "checked" | "checked_many" | "selected")))
        .filter_map(|l| l["seq"].as_u64())
        .collect();
    for seq in changed.iter().rev() {
        let already = panel.lines().iter().any(|l| l["reverts"] == json!(seq) && l["ok"] == json!(true));
        if !already {
            panel.call("bc_revert", json!({ "seq": seq })).map_err(|e| format!("rollback of action {seq} failed: {e}"))?;
        }
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_operation_passes() {
    let Ok(out) = std::env::var("EVAL_OUT") else {
        eprintln!("skipped: run scripts/eval-models.sh");
        return;
    };
    let model = std::env::var("EVAL_MODEL").unwrap_or_default();
    let target = match std::env::var("EVAL_ID") {
        Ok(id) if !id.is_empty() => models::ChatTarget::from_id(&id, &models::Store::new(llama::data_dir())),
        _ => models::ChatTarget::llama(),
    };
    let repeats: usize = std::env::var("EVAL_REPEATS").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    let wanted: Vec<String> = std::env::var("EVAL_OPS").map(|v| v.split(',').filter(|s| !s.is_empty()).map(str::to_string).collect()).unwrap_or_default();
    serve();
    let binary = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/release/bigcommerce-manager");
    let manager = mcp::Manager::new(binary);
    let panel = Panel { manager: &manager };
    let mut log = std::fs::OpenOptions::new().create(true).append(true).open(out).expect("open EVAL_OUT");
    let mut failures = 0;
    for scenario in SCENARIOS.iter().filter(|s| wanted.is_empty() || wanted.iter().any(|w| w == s.name)) {
        for run in 1..=repeats {
            panel.open("dashboard");
            panel.open(scenario.start);
            let fresh = panel.last_seq();
            (scenario.setup)(&panel);
            let before = panel.last_seq();
            let started = std::time::Instant::now();
            // A unique fixture owned for this run, removed when the run ends.
            let upload = scenario.ask.contains("{UPLOAD}").then(|| temp_upload(run));
            let ask = match &upload {
                Some(file) => scenario.ask.replace("{UPLOAD}", &file.0.to_string_lossy()),
                None => scenario.ask.to_string(),
            };
            let mut history = Vec::new();
            let result = agent::run_turn(&manager, &target, &mut history, &ask, &agent::Turn::default(), &AtomicBool::new(false), Some(&(fresh + 1..=before).collect::<Vec<u64>>())).await;
            let mut errors = Vec::new();
            let (verdict, reply, tools) = match result {
                Ok((reply, steps)) => {
                    errors = steps.iter().filter(|s| !s.ok).map(|s| format!("{} {}: {}", s.tool, s.args, s.summary)).collect();
                    let tools: Vec<String> = steps.iter().map(|s| format!("{}{}", s.tool, if s.ok { "" } else { "!" })).collect();
                    if std::env::var("EVAL_TRACE").is_ok() {
                        for s in &steps {
                            eprintln!("  {} {} -> {} {}", s.tool, s.args, s.ok, s.summary.replace('\n', " ").chars().take(260).collect::<String>());
                        }
                    }
                    let verdict = (scenario.verify)(&panel, &Turn { reply: reply.clone(), steps: &steps }).and_then(|()| roll_back(&panel, before));
                    (verdict, reply, tools)
                }
                Err(error) => (Err(error), String::new(), Vec::new()),
            };
            failures += usize::from(verdict.is_err());
            let line = json!({
                "model": model, "op": scenario.name, "run": run, "pass": verdict.is_ok(),
                "why": verdict.err(), "tools": tools, "errors": errors, "reply": reply.chars().take(300).collect::<String>(),
                "secs": started.elapsed().as_secs(),
            });
            writeln!(log, "{line}").expect("write the result");
        }
    }
    assert_eq!(failures, 0, "{failures} runs failed. See EVAL_OUT.");
}

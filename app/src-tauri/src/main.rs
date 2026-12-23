//! Tauri shell: one window, and a manager process and a model server it owns.
//!
//! The window talks to the same `bigcommerce-manager` binary everything else
//! uses, so the app adds a face rather than a second implementation.

pub mod agent;
pub mod chats;
pub mod deps;
pub mod guard;
pub mod llama;
pub mod live;
pub mod mcp;
pub mod models;
pub mod ollama;
pub mod ops;
pub mod update;

use std::sync::Mutex;


use serde_json::{json, Value};
use tauri::{AppHandle, Emitter as _, Manager as _, State};

struct App {
    manager: mcp::Manager,
    model: llama::Model,
    models: models::Store,
    ollama: Mutex<Option<(std::time::Instant, Value)>>,
    chats: Mutex<chats::Chats>,
    ops: ops::Ops,
    turn: agent::Turn,
    stop: std::sync::atomic::AtomicBool,
}

fn configured_store() -> Option<String> {
    std::fs::read_to_string(dirs::home_dir().unwrap_or_default().join(".config/bigcommerce-manager/config.json"))
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|v| v.get("storeUrl").and_then(Value::as_str).map(str::to_string))
}

/// The sign-in check judges the page the browser is on, so open the control
/// panel first. A signed-out store lands on the login page instead.
fn check_sign_in(manager: &mcp::Manager) -> bool {
    let answer = manager.with(|m| {
        m.call("bc_open", json!({}))?;
        m.call("bc_login", json!({ "action": "status" }))
    });
    matches!(answer, Ok(Ok(text)) if says_signed_in(&text))
}

fn says_signed_in(answer: &str) -> bool {
    serde_json::from_str::<Value>(answer).ok().and_then(|v| v.get("signedIn")?.as_bool()).unwrap_or(false)
}

fn active_model(app: &App) -> Result<&'static models::CatalogEntry, String> {
    let id = app.models.active_id();
    models::entry(&id).ok_or_else(|| format!("the saved model {id} is not in the catalog"))
}

fn cached_ollama(app: &App) -> Value {
    app.ollama
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(|(_, value)| value.clone()))
        .unwrap_or_else(|| {
            json!({
                "local": { "reachable": false, "base": ollama::local_base(), "models": [], "error": null },
                "cloud": {
                    "reachable": false,
                    "base": ollama::cloud_base(),
                    "keySet": app.models.cloud_key().is_some(),
                    "models": [],
                    "error": null,
                },
            })
        })
}

/// The Ollama lists change rarely and the window polls status often, so the
/// upstream answers are reused for a few seconds.
async fn ollama_now(app: &App) -> Value {
    if let Ok(guard) = app.ollama.lock() {
        if let Some((at, value)) = guard.as_ref() {
            if at.elapsed() < std::time::Duration::from_secs(5) {
                return value.clone();
            }
        }
    }
    let fresh = ollama::status(&app.models).await;
    if let Ok(mut guard) = app.ollama.lock() {
        *guard = Some((std::time::Instant::now(), fresh.clone()));
    }
    fresh
}

fn forget_ollama(app: &App) {
    if let Ok(mut guard) = app.ollama.lock() {
        *guard = None;
    }
}

fn describe_ollama(app: &App, ollama: &Value) -> Option<Value> {
    let id = app.models.active_id();
    let (name, provider) = models::ollama_target(&id)?;
    let side = match provider {
        models::Provider::OllamaLocal => &ollama["local"],
        _ => &ollama["cloud"],
    };
    let found = side["models"].as_array().and_then(|list| list.iter().find(|m| m["id"] == name));
    let bytes = found.and_then(|m| m["bytes"].as_u64()).unwrap_or(0);
    // Unknown stays null, so the window can say tool support is not known.
    let tools = found.and_then(|m| m["tools"].as_bool());
    Some(json!({
        "id": id,
        "name": name,
        "provider": provider.id(),
        "providerLabel": provider.label(),
        "tools": tools,
        "file": Value::Null,
        "url": side["base"],
        "bytes": bytes,
        "sizeBytes": bytes,
        "parameterSize": found.and_then(|m| m["parameterSize"].as_str()).unwrap_or(""),
        "quantization": found.and_then(|m| m["quantization"].as_str()).unwrap_or(""),
        "licence": "",
        "note": if provider == models::Provider::OllamaLocal { "Served by Ollama on this computer." } else { "Served by Ollama Cloud." },
        "present": true,
        "reachable": side["reachable"],
        "error": side["error"],
    }))
}

fn model_status(app: &App) -> Value {
    let ollama = cached_ollama(app);
    let active_id = app.models.active_id();
    let active = match models::entry(&active_id) {
        Some(entry) => app.models.describe(entry),
        None => describe_ollama(app, &ollama).unwrap_or(Value::Null),
    };
    json!({
        "active": active,
        "catalog": models::CATALOG.iter().map(|e| app.models.describe(e)).collect::<Vec<_>>(),
        "serverInstalled": llama::server_binary().exists(),
        "serverPath": llama::server_binary().display().to_string(),
        "running": app.model.is_running(),
        "endpoint": llama::endpoint("/v1"),
        "log": app.model.last_log(),
        "ollama": ollama,
    })
}

async fn model_status_now(app: &App) -> Value {
    ollama_now(app).await;
    let mut status = model_status(app);
    status["reachable"] = json!(llama::server_answers().await);
    status["served"] = json!(llama::served_model().await);
    status
}

#[tauri::command(async)]
async fn boot(app: AppHandle) -> Value {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<App>();
        mcp::refresh_copy();
        let binary = mcp::manager_binary();
        let manager = mcp::Manager::new(binary);
        let signed_in = configured_store().is_some() && check_sign_in(&manager);
        let tools = manager.with(|m| m.tools()).ok().and_then(|r| r.ok()).unwrap_or_default();
        *state.manager.client.lock().unwrap() = manager.client.lock().unwrap().take();
        json!({
            "store": configured_store(),
            "binary": state.manager.binary.display().to_string(),
            "signedIn": signed_in,
            "tools": tools.len(),
            "model": model_status(&state),
            "live": live::state(),
            "version": env!("CARGO_PKG_VERSION"),
        })
    })
    .await
    .unwrap_or_else(|e| json!({ "error": e.to_string() }))
}

#[tauri::command(async)]
async fn mcp_tools(app: AppHandle) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<App>();
        let tools = state.manager.with(|m| m.tools())??;
        Ok(json!(tools
            .iter()
            .map(|t| json!({
                "name": t.get("name"),
                "title": t.get("title"),
                "description": t.get("description"),
            }))
            .collect::<Vec<_>>()))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command(async)]
async fn mcp_call(name: String, args: Option<Value>, app: AppHandle) -> Value {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<App>();
        match state.manager.with(|m| m.call(&name, args.unwrap_or(json!({})))) {
            Ok(Ok(text)) => json!({ "ok": true, "text": text }),
            Ok(Err(text)) => json!({ "ok": false, "text": text }),
            Err(e) => json!({ "ok": false, "text": e }),
        }
    })
    .await
    .unwrap_or_else(|e| json!({ "ok": false, "text": e.to_string() }))
}

fn with_chats<R>(state: &App, change: impl FnOnce(&mut chats::Chats) -> R) -> Result<R, String> {
    let mut chats = state.chats.lock().map_err(|e| e.to_string())?;
    let result = change(&mut chats);
    chats.save(&llama::data_dir())?;
    Ok(result)
}

/// The run the manager is recording into and every action line it has.
fn recorded_lines(state: &App) -> (String, Vec<Value>) {
    let log = state.manager.with(|m| m.call("bc_session", json!({ "action": "log" })));
    let log: Value = log.ok().and_then(Result::ok).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let run = log["dir"].as_str().unwrap_or("").to_string();
    let lines = log["lines"].as_array().cloned().unwrap_or_default();
    (run, lines)
}

fn seqs_of(lines: &[Value]) -> Vec<u64> {
    lines.iter().filter_map(|l| l["seq"].as_u64()).collect()
}

/// The action lines that appeared since `before`.
fn new_actions(before: &[Value], after: &[Value]) -> Vec<Value> {
    let seen: std::collections::HashSet<u64> = seqs_of(before).into_iter().collect();
    after
        .iter()
        .filter(|l| l["seq"].as_u64().is_some_and(|s| !seen.contains(&s)))
        .cloned()
        .collect()
}

/// Match the turn's model-visible steps to the action lines the manager wrote,
/// so a concurrent reservation from another process cannot land in the range.
fn steps_to_seqs(steps: &[agent::Step], lines: &[Value]) -> Vec<u64> {
    let mut used: Vec<u64> = Vec::new();
    let mut seqs: Vec<u64> = Vec::new();
    for step in steps {
        // bc_open is audited as the goto it performs.
        let want = if step.tool == "bc_open" { "goto" } else { step.tool.trim_start_matches("bc_") };
        let same_outcome = |l: &Value| l["ok"].as_bool() == Some(step.ok);
        let pick = lines
            .iter()
            .find(|l| {
                let seq = l["seq"].as_u64().unwrap_or(0);
                !used.contains(&seq) && same_outcome(l) && l["tool"].as_str() == Some(want) && l["args"] == step.args
            })
            .or_else(|| {
                lines.iter().find(|l| {
                    let seq = l["seq"].as_u64().unwrap_or(0);
                    !used.contains(&seq) && same_outcome(l) && l["tool"].as_str() == Some(want)
                })
            });
        if let Some(seq) = pick.and_then(|l| l["seq"].as_u64()) {
            used.push(seq);
            seqs.push(seq);
        }
    }
    seqs
}

#[tauri::command]
async fn agent_message(text: String, state: State<'_, App>) -> Result<Value, String> {
    // Reset before anything that can wait, so a stop pressed during the wait
    // is not cleared by this turn.
    state.stop.store(false, std::sync::atomic::Ordering::SeqCst);
    let (chat, mut history) = with_chats(&state, |chats| {
        let id = chats.active_id();
        chats.say(id, "user", &text);
        (id, chats.active().history.clone())
    })?;
    let (run_before, lines_before) = recorded_lines(&state);
    let mine: Vec<u64> = with_chats(&state, |chats| {
        chats
            .get_mut(chat)
            .map(|chat| chat.actions.iter().filter(|a| a.run == run_before).map(|a| a.seq).collect())
            .unwrap_or_default()
    })?;
    let target = models::ChatTarget::active(&state.models);
    let result = agent::run_turn(&state.manager, &target, &mut history, &text, &state.turn, &state.stop, Some(&mine)).await;

    let (run, lines_after) = recorded_lines(&state);
    let fresh = if run == run_before { new_actions(&lines_before, &lines_after) } else { lines_after };
    let steps_for_seqs: &[agent::Step] = result.as_ref().map(|(_, steps)| steps.as_slice()).unwrap_or(&[]);
    let seqs = if steps_for_seqs.is_empty() { seqs_of(&fresh) } else { steps_to_seqs(steps_for_seqs, &fresh) };
    let reply = match &result {
        Ok((reply, _)) => reply.clone(),
        Err(error) => format!("That failed: {error}"),
    };
    with_chats(&state, |chats| {
        chats.say(chat, "agent", &reply);
        if let Some(chat) = chats.get_mut(chat) {
            chat.history = history;
            if !run.is_empty() {
                chat.actions.extend(seqs.into_iter().map(|seq| chats::ActionRef { run: run.clone(), seq }));
            }
        }
    })?;
    let (reply, steps) = result?;
    Ok(json!({
        "reply": reply,
        "summary": agent::describe(&steps),
        "steps": steps.iter().map(|s| json!({
            "tool": s.tool, "args": s.args, "ok": s.ok, "summary": s.summary
        })).collect::<Vec<_>>(),
        "live": live::state(),
    }))
}

#[tauri::command(async)]
fn chats_list(state: State<'_, App>) -> Result<Value, String> {
    with_chats(&state, |chats| chats.summary())
}

#[tauri::command(async)]
fn chat_create(state: State<'_, App>) -> Result<Value, String> {
    with_chats(&state, |chats| {
        chats.create();
        chats.summary()
    })
}

#[tauri::command(async)]
fn chat_select(id: u64, state: State<'_, App>) -> Result<Value, String> {
    with_chats(&state, |chats| chats.select(id).map(|()| chats.summary()))?
}

/// The current chat's actions, and the run that can still be reverted.
#[tauri::command(async)]
async fn chat_actions(app: AppHandle) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<App>();
        let actions = with_chats(&state, |chats| chats.active().actions.clone())?;
        let lines = chats::lines_of(&actions, |run| live::lines(std::path::Path::new(run)));
        let (run, _) = recorded_lines(&state);
        Ok(json!({ "lines": lines, "run": run }))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Revert one action of the chat that asked for it, and count the revert as
/// that chat's even if the selection changes while the revert runs.
#[tauri::command(async)]
async fn chat_revert(seq: u64, app: AppHandle) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<App>();
        let chat = with_chats(&state, |chats| chats.active_id())?;
        let (run_before, lines_before) = recorded_lines(&state);
        let answer = state.manager.with(|m| m.call("bc_revert", json!({ "seq": seq })))?;
        let (run, lines_after) = recorded_lines(&state);
        if run == run_before {
            let seqs = seqs_of(&new_actions(&lines_before, &lines_after));
            with_chats(&state, |chats| {
                if let Some(chat) = chats.get_mut(chat) {
                    chat.actions.extend(seqs.into_iter().map(|seq| chats::ActionRef { run: run.clone(), seq }));
                }
            })?;
        }
        Ok(match answer {
            Ok(text) => json!({ "ok": true, "text": text }),
            Err(text) => json!({ "ok": false, "text": text }),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command(async)]
async fn store_set(store: String, app: AppHandle) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<App>();
        let store = store
            .trim()
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_end_matches('/')
            .to_string();
        if store.is_empty() {
            return Err("Enter the store address first".to_string());
        }
        state.manager.with(|m| m.call("bc_config", json!({ "store": format!("https://{store}") })))??;
        state.manager.restart()?;
        Ok(json!({ "store": store }))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// `open` brings up a window for a person to sign in; `done` checks the result.
#[tauri::command(async)]
async fn login(action: String, app: AppHandle) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<App>();
        let signed_in = action == "done";
        let result = state.manager.with(|m| m.call("bc_login", json!({ "action": action })));
        let message = match &result {
            Ok(Ok(text)) | Ok(Err(text)) => text.clone(),
            Err(e) => e.clone(),
        };
        let signed = signed_in && says_signed_in(&message);
        Ok(json!({ "signedIn": signed, "message": message }))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command(async)]
fn turn_state(state: State<'_, App>) -> Value {
    let mut turn = state.turn.snapshot();
    turn["stopping"] = json!(state.stop.load(std::sync::atomic::Ordering::SeqCst));
    turn
}

/// Ask the running turn to stop. The action in flight finishes first.
#[tauri::command(async)]
fn agent_cancel(state: State<'_, App>) {
    state.stop.store(true, std::sync::atomic::Ordering::SeqCst);
}

#[tauri::command(async)]
fn live_state() -> Value {
    live::state()
}

#[tauri::command(async)]
fn artifacts() -> Value {
    live::artifacts()
}

#[tauri::command(async)]
fn run_text(name: String) -> Result<String, String> {
    live::run_text(&name)
}

#[tauri::command]
async fn model_status_command(state: State<'_, App>) -> Result<Value, String> {
    Ok(model_status_now(&state).await)
}

#[tauri::command]
async fn model_select(id: String, state: State<'_, App>) -> Result<Value, String> {
    state.models.set_active(&id)?;
    state.model.stop();
    forget_ollama(&state);
    Ok(model_status_now(&state).await)
}

#[tauri::command]
async fn model_download(id: String, state: State<'_, App>) -> Result<Value, String> {
    let entry = models::entry(&id).ok_or_else(|| format!("unknown model {id}"))?;
    let op = state.ops.begin("download", &format!("Download {}", entry.name));
    let result = llama::download(entry.url, &state.models.model_path(entry.file), |seen, total| op.progress(seen, total)).await;
    op.end(&result);
    result?;
    op.line("info", &format!("{} is ready", entry.name));
    Ok(model_status_now(&state).await)
}

#[tauri::command]
async fn model_start(app: AppHandle, state: State<'_, App>) -> Result<Value, String> {
    if models::ollama_target(&state.models.active_id()).is_some() {
        let status = model_status_now(&state).await;
        let reachable = status["active"]["reachable"].as_bool().unwrap_or(false);
        let tools = status["active"]["tools"].as_bool();
        let name = status["active"]["name"].as_str().unwrap_or("this model");
        let message = if !reachable {
            status["active"]["error"].as_str().unwrap_or("Ollama is not reachable").to_string()
        } else if tools == Some(false) {
            format!("{name} does not support tools")
        } else if tools.is_none() {
            format!("{name} does not report tool support, so the agent cannot use it. Refresh the model list and try again.")
        } else {
            "Served by Ollama; nothing to load".to_string()
        };
        return Ok(json!({ "ok": reachable && tools == Some(true), "message": message, "status": status }));
    }
    let entry = active_model(&state)?;
    if !state.models.is_present(entry) {
        return Err(format!("{} is not downloaded yet", entry.name));
    }
    let op = state.ops.begin("model", &format!("Load {}", entry.name));
    let result = state.model.start(&state.models.model_path(entry.file));
    op.end(&result);
    if result.is_ok() {
        tauri::async_runtime::spawn(wait_for_server(app, op));
    }
    let started = result.is_ok();
    let message = result.unwrap_or_else(|e| e);
    Ok(json!({ "ok": started, "message": message, "status": model_status(&state) }))
}

/// A large file takes a while to load, so the server is started and then
/// watched until it answers, or until it has clearly died.
async fn wait_for_server(app: AppHandle, op: ops::OpHandle) {
    let started = std::time::Instant::now();
    let limit = std::time::Duration::from_secs(120);
    while started.elapsed() < limit {
        if llama::server_answers().await {
            let name = llama::served_model().await.unwrap_or_else(|| "the model".to_string());
            op.line("info", &format!("serving {name}"));
            op.finish("done", "ready");
            return;
        }
        if !app.state::<App>().model.is_running() {
            let why: Vec<String> = app.state::<App>().model.last_log().into_iter().rev().take(3).collect();
            op.finish("failed", &format!("llama-server stopped: {}", why.into_iter().rev().collect::<Vec<_>>().join(" | ")));
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    op.finish("failed", "the model server did not answer within two minutes");
}

#[tauri::command]
async fn model_stop(state: State<'_, App>) -> Result<Value, String> {
    let op = state.ops.begin("model", "Stop the model server");
    state.model.stop();
    op.finish("done", "stopped");
    Ok(model_status_now(&state).await)
}

/// Save or clear the Ollama Cloud API key. The key is never sent back to the window.
#[tauri::command]
async fn ollama_set_key(key: String, state: State<'_, App>) -> Result<Value, String> {
    state.models.set_cloud_key(Some(&key))?;
    forget_ollama(&state);
    Ok(model_status_now(&state).await)
}

#[tauri::command]
async fn ollama_refresh(state: State<'_, App>) -> Result<Value, String> {
    forget_ollama(&state);
    Ok(model_status_now(&state).await)
}

#[tauri::command(async)]
fn deps_status() -> Value {
    deps::status()
}

#[tauri::command]
async fn deps_install(kind: String, state: State<'_, App>) -> Result<Value, String> {
    let label = deps::status()["deps"]
        .as_array()
        .and_then(|d| d.iter().find(|d| d["name"] == kind))
        .and_then(|d| d["label"].as_str())
        .unwrap_or(&kind)
        .to_string();
    let op = state.ops.begin("install", &format!("Install {}", label));
    let result = deps::install(&kind, &op).await;
    op.end(&result);
    result
}

#[tauri::command]
async fn update_check() -> Value {
    update::check(env!("CARGO_PKG_VERSION")).await
}

/// Swap the installed app for the newest release and restart it.
#[tauri::command]
async fn update_install(state: State<'_, App>) -> Result<Value, String> {
    let check = update::check(env!("CARGO_PKG_VERSION")).await;
    if check.pointer("/app/available").and_then(Value::as_bool) != Some(true) {
        return Err("no update is available for this version".to_string());
    }
    let asset: Value = check.pointer("/app/asset").cloned().filter(|a| !a.is_null()).ok_or("this release has no download for this platform")?;
    let name = asset.get("name").and_then(Value::as_str).unwrap_or("release").to_string();
    let url = asset
        .get("url")
        .and_then(Value::as_str)
        .filter(|u| !u.is_empty())
        .ok_or("the release download has no address")?;
    let version = check.pointer("/app/latest").and_then(Value::as_str).unwrap_or("the newest release");
    let op = state.ops.begin("update", &format!("Update to {version}"));
    let result = update::install(url, &name, &op).await;
    op.end(&result);
    result?;
    state.model.stop();
    std::process::exit(0)
}

#[tauri::command(async)]
fn ops_history(state: State<'_, App>) -> Value {
    json!(state.ops.history(&llama::data_dir()))
}

#[tauri::command(async)]
fn open_path(path: String) -> Result<(), String> {
    let open = if cfg!(target_os = "macos") {
        ("open", vec![path])
    } else if cfg!(windows) {
        ("explorer", vec![path])
    } else {
        ("xdg-open", vec![path])
    };
    std::process::Command::new(open.0).args(open.1).spawn().map(|_| ()).map_err(|e| e.to_string())
}

fn new_app(handle: AppHandle) -> App {
    let root = llama::data_dir();
    ops::prune(&root);
    App {
        manager: mcp::Manager::new(mcp::manager_binary()),
        model: llama::Model::new(handle.clone()),
        models: models::Store::new(llama::data_dir()),
        ollama: Mutex::new(None),
        chats: Mutex::new(chats::Chats::load(&llama::data_dir())),
        turn: agent::Turn::default(),
        stop: std::sync::atomic::AtomicBool::new(false),
        ops: ops::Ops::new(move |op| {
            ops::record(&root, op);
            let _ = handle.emit("op", op.clone());
        }),
    }
}

fn main() {
    mcp::refresh_copy();
    tauri::Builder::default()
        .register_uri_scheme_protocol("bcm", |_ctx, request| {
            live::serve_asset(request.uri().path(), request.headers().get("range").and_then(|value| value.to_str().ok()))
        })
        .setup(|app| {
            app.manage(new_app(app.handle().clone()));
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_title("BigCommerce Manager");
            }
            if let Some(installed) = std::env::current_exe().ok().and_then(|exe| update::installed_bundle(&exe)) {
                update::remove_previous(&installed);
            }
            if std::env::var_os("BCM_INSTALL_UPDATE_AT_START").is_some() {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let _ = update_install(handle.state::<App>()).await;
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            boot,
            mcp_tools,
            mcp_call,
            agent_message,
            agent_cancel,
            turn_state,
            live_state,
            artifacts,
            run_text,
            store_set,
            login,
            model_status_command,
            model_select,
            model_download,
            model_start,
            model_stop,
            ollama_set_key,
            ollama_refresh,
            deps_status,
            deps_install,
            update_check,
            update_install,
            ops_history,
            open_path,
            chats_list,
            chat_create,
            chat_select,
            chat_actions,
            chat_revert,
        ])
        .run(tauri::generate_context!())
        .expect("the app window failed to start");
}

#[cfg(test)]
mod tests {
    use super::says_signed_in;

    #[test]
    fn a_signed_in_answer_is_connected() {
        assert!(says_signed_in("{\n  \"signedIn\": true\n}"));
    }

    #[test]
    fn a_signed_out_answer_or_an_error_is_not_connected() {
        assert!(!says_signed_in("{\"signedIn\": false}"));
        assert!(!says_signed_in("no_store: No store configured"));
        assert!(!says_signed_in("{}"));
    }
}

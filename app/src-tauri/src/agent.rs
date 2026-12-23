//! The chat agent.
//!
//! A small, explicit loop: give the model the manager's own tool schemas, run
//! whatever it asks for, feed the results back, and stop when it answers or runs
//! out of steps. Every step is reported to the UI as it happens, including the
//! failures, because the point of the app is to show what the agent did and what
//! went wrong.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use serde_json::{json, Value};

use super::guard::{attached_answer, best_label, compact, direct_answer, file_to_attach, offered, only_attaches, prepare, refusal, repeat_refusal, required, same_again, undo_list};
use super::live;
use super::mcp::Manager;
use super::models::{ChatTarget, Provider};

const MAX_STEPS: usize = 12;
/// One reply can carry many calls, so calls are capped as well as replies.
const MAX_CALLS: usize = 16;
/// Calls a plain attach request gets before the app attaches the file itself.
const WANDERED: usize = 4;
const ROWS: &str = "tbody tr";

const SYSTEM: &str = "You operate the BigCommerce control panel with the tools you are given. \
Do the task with tools, then answer in one or two sentences.\n\n\
Pages: /manage/dashboard, /manage/orders, /manage/products, /manage/customers. Open one with bc_goto.\n\n\
How to do each task:\n\
- Which page am I on: call bc_status.\n\
- Read a list: bc_query with selector tbody tr, then list the names from that result.\n\
- Filter a list: bc_type with text set to the field's label, for example Filter by Keyword, and value set to the words. Then bc_query with selector tbody tr.\n\
- Choose from a dropdown: bc_select with text set to the dropdown's label and value set to the choice.\n\
- Tick one checkbox: bc_check with text set to its label and checked true. Several: bc_check_many with on set to their labels.\n\
- Next or previous page of a list: bc_next_page, then bc_query with selector tbody tr.\n\
- Open a form: bc_click with text set to the button's label, for example Add Product. Never press Save unless asked.\n\
- Undo something, or apply it again: call bc_revert with the seq written in the list of earlier actions. \
If that list says an action cannot be undone, tell the user it cannot be undone and do nothing else.\n\n\
Rules: every name and number in your answer must come from a tool result. If a tool returns an error, read it \
and try a different call, using bc_page to see the page. Before anything that deletes, publishes, charges or \
sends, ask the user to confirm and do nothing until they do.";

/// MCP tools are already JSON Schema; the OpenAI shape needs them wrapped.
fn tool_specs(tools: &[Value], request: &str) -> Value {
    Value::Array(
        tools
            .iter()
            .filter(|t| t["name"].as_str().is_some_and(|n| offered(request, n)))
            .filter_map(|t| {
                Some(json!({
                    "type": "function",
                    "function": {
                        "name": t.get("name")?,
                        "description": t.get("description").cloned().unwrap_or(Value::String(String::new())),
                        "parameters": t.get("inputSchema").cloned().unwrap_or(json!({"type":"object","properties":{}})),
                    }
                }))
            })
            .collect(),
    )
}

pub struct Step {
    pub tool: String,
    pub args: Value,
    pub ok: bool,
    pub summary: String,
}

/// One call the agent made while a turn runs. `ok` is empty while it runs.
#[derive(Clone)]
pub struct Call {
    pub tool: String,
    pub args: Value,
    pub ok: Option<bool>,
    pub summary: String,
    pub ms: u64,
}

/// What the window can see of a turn while it runs. The window reads it
/// between calls, so it can show each action as it starts and ends.
#[derive(Default)]
pub struct Turn {
    pub running: AtomicBool,
    pub thinking: AtomicBool,
    calls: Mutex<Vec<Call>>,
}

impl Turn {
    fn calls(&self) -> std::sync::MutexGuard<'_, Vec<Call>> {
        self.calls.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn reset(&self) {
        self.calls().clear();
        self.thinking.store(false, Ordering::SeqCst);
    }

    pub fn opened(&self, tool: &str, args: &Value) -> usize {
        let mut calls = self.calls();
        calls.push(Call { tool: tool.to_string(), args: args.clone(), ok: None, summary: String::new(), ms: 0 });
        calls.len() - 1
    }

    pub fn closed(&self, index: usize, ok: bool, summary: &str, ms: u64) {
        let mut calls = self.calls();
        if let Some(call) = calls.get_mut(index) {
            call.ok = Some(ok);
            call.summary = summary.chars().take(400).collect();
            call.ms = ms;
        }
    }

    pub fn snapshot(&self) -> Value {
        let calls: Vec<Value> = self
            .calls()
            .iter()
            .map(|c| json!({ "tool": c.tool, "args": c.args, "ok": c.ok, "summary": c.summary, "ms": c.ms }))
            .collect();
        json!({
            "running": self.running.load(Ordering::SeqCst),
            "thinking": self.thinking.load(Ordering::SeqCst),
            "calls": calls,
        })
    }
}

struct Running<'a>(&'a AtomicBool);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// A model that has read the page twice running is going round in circles, so
/// for one step it has to act or answer.
fn without_a_third_read(mut specs: Value, steps: &[Step]) -> Value {
    let looping = steps.len() >= 2 && steps[steps.len() - 2..].iter().all(|s| s.tool == "bc_page");
    if let Some(list) = specs.as_array_mut().filter(|_| looping) {
        list.retain(|t| t["function"]["name"] != "bc_page");
    }
    specs
}

/// Should this call be refused as a repeat of one that already failed? Never
/// the page read: it is the recovery the refusal asks for.
fn repeats_failure(failed: &[String], name: &str, key: &str) -> bool {
    name != "bc_page" && failed.contains(&key.to_string())
}

/// A call the app makes itself, shown in the turn like any other.
fn app_call(manager: &Manager, turn: &Turn, name: &str, args: Value) -> Result<(Step, String), String> {
    let index = turn.opened(name, &args);
    let started = std::time::Instant::now();
    let (text, ok) = match manager.with(|m| m.call(name, args.clone()))? {
        Ok(text) => (text, true),
        Err(text) => (text, false),
    };
    turn.closed(index, ok, &text, started.elapsed().as_millis() as u64);
    let step = Step { tool: name.to_string(), args, ok, summary: text.chars().take(400).collect() };
    Ok((step, text))
}

/// The app attaches the file a plain attach request names, shown to the model
/// as its own call. Gives the answer to end the turn with when it worked.
fn attach(manager: &Manager, turn: &Turn, path: &str, history: &mut Vec<Value>, steps: &mut Vec<Step>) -> Result<Option<String>, String> {
    let args = json!({ "selector": "input[type=file]", "path": path });
    let (step, result) = app_call(manager, turn, "bc_upload", args.clone())?;
    let attached = step.ok;
    steps.push(step);
    history.push(json!({ "role": "assistant", "content": "", "tool_calls": [{ "id": "app_upload", "type": "function", "function": { "name": "bc_upload", "arguments": args.to_string() } }] }));
    history.push(json!({ "role": "tool", "tool_call_id": "app_upload", "content": compact(&result) }));
    Ok(attached.then(|| {
        let answer = attached_answer(&result);
        history.push(json!({ "role": "assistant", "content": answer }));
        answer
    }))
}

/// A model often names a field nearly right, or not at all. Find the field it
/// meant on the page and make the call again. Returns the arguments the retry
/// used, so the recorded step names the label that actually worked.
fn with_real_label(manager: &Manager, name: &str, args: &Value) -> Result<Option<(Value, Result<String, String>)>, String> {
    let role = match name {
        "bc_type" => "textbox",
        "bc_select" => "combobox",
        "bc_check" => "checkbox",
        _ => return Ok(None),
    };
    let Ok(listing) = manager.with(|m| m.call("bc_page", json!({ "mode": "elements" })))? else { return Ok(None) };
    let Some(label) = best_label(&listing, role, args["text"].as_str().unwrap_or("")) else { return Ok(None) };
    let mut again = args.clone();
    if let Some(map) = again.as_object_mut() {
        map.remove("ref");
        map.remove("selector");
        map.insert("text".into(), json!(label));
    }
    let answer = manager.with(|m| m.call(name, again.clone()))?;
    Ok(Some((again, answer)))
}

/// The request body for one model call. llama.cpp is told not to think through
/// the model's template; Ollama takes its own `think` flag and rejects the
/// llama.cpp template setting.
pub fn chat_body(target: &ChatTarget, messages: Vec<Value>, tools: Value) -> Value {
    let mut body = json!({
        "model": target.model,
        "messages": messages,
        "tools": tools,
        "tool_choice": "auto",
        "temperature": 0.2,
        // Ollama models that think spend part of the reply on their reasoning;
        // the cap has to leave room for the call that follows it.
        "max_tokens": if target.provider == Provider::LlamaCpp { 1024 } else { 4096 },
    });
    if target.provider == Provider::LlamaCpp {
        // A thinking model spends minutes a turn on these small steps.
        body["chat_template_kwargs"] = json!({ "enable_thinking": false });
    } else {
        body["think"] = json!(false);
    }
    body
}

/// Send one chat request to the active target. A refused request keeps the
/// server's message, because that is where Ollama says a model has no tools or
/// the key was rejected.
pub async fn complete(target: &ChatTarget, body: &Value) -> Result<Value, String> {
    // Bounded so a stalled server cannot hold the turn forever. The total
    // timeout is generous enough for a slow local model to finish a reply.
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    let client = CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(10))
            .timeout(std::time::Duration::from_secs(300))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    });
    if target.provider == Provider::OllamaCloud {
        if let Err(why) = super::ollama::cloud_root() {
            return Err(why);
        }
    }
    let mut request = client.post(&target.url).json(body);
    if let Some(key) = &target.api_key {
        request = request.bearer_auth(key);
    }
    let answer = request
        .send()
        .await
        .map_err(|e| {
            if target.provider == Provider::LlamaCpp {
                format!("the model server is not answering ({e}); start it from the model panel")
            } else {
                format!("{} is not answering at {} ({e})", target.provider.label(), target.url)
            }
        })?;
    let status = answer.status();
    let text = answer.text().await.map_err(|e| e.to_string())?;
    let reply: Value = serde_json::from_str(&text)
        .map_err(|_| format!("{} answered {status}: {}", target.provider.label(), text.chars().take(240).collect::<String>()))?;
    if !status.is_success() {
        let why = reply.pointer("/error/message").and_then(Value::as_str).unwrap_or("the request was refused");
        return Err(format!("{} answered {status}: {why}", target.provider.label()));
    }
    Ok(reply)
}

/// One user turn: model, tools, model again, until it answers, is stopped, or
/// runs out of steps. Whatever ran before a stop is in the manager's audit log.
pub async fn run_turn(
    manager: &Manager,
    target: &ChatTarget,
    history: &mut Vec<Value>,
    user_text: &str,
    turn: &Turn,
    stop: &AtomicBool,
    mine: Option<&[u64]>,
) -> Result<(String, Vec<Step>), String> {
    let tools = manager.with(|m| m.tools())??;
    turn.reset();
    turn.running.store(true, Ordering::SeqCst);
    let _running = Running(&turn.running);
    let log = manager.with(|m| m.call("bc_session", json!({ "action": "log" })))?.unwrap_or_default();
    let log: Value = serde_json::from_str(&log).unwrap_or_default();
    let mut lines = log["lines"].as_array().cloned().unwrap_or_default();
    if let Some(mine) = mine {
        lines.retain(|l| l["seq"].as_u64().is_some_and(|seq| mine.contains(&seq)));
    }
    let earlier = undo_list(&lines);
    // Listed only when asked to undo: otherwise a small model starts undoing.
    let undoing = required(user_text).is_some_and(|r| r.0.contains(&"bc_revert"));
    let content = if earlier.is_empty() || !undoing { user_text.to_string() } else { format!("{user_text}\n\n{earlier}") };
    history.push(json!({ "role": "user", "content": content }));
    if let Some(answer) = direct_answer(user_text) {
        history.push(json!({ "role": "assistant", "content": answer }));
        return Ok((answer, Vec::new()));
    }
    let mut listing = String::new();
    let mut reverted = 0;
    let mut last: Option<String> = None;
    let mut reminders = 0;
    let mut steps = Vec::new();
    // A small model will happily repeat a call that just failed; the same
    // arguments will fail again. Refuse the repeat so it has to re-read.
    let mut failed: Vec<String> = Vec::new();

    for _ in 0..MAX_STEPS {
        if stop.load(Ordering::SeqCst) {
            return Ok((stopped(&steps), steps));
        }
        // A model that wanders instead of attaching never gives up either.
        if steps.len() >= WANDERED && reminders < 2 && !steps.iter().any(|s: &Step| s.ok && s.tool == "bc_upload") {
            if let Some(path) = file_to_attach(user_text) {
                reminders += 1;
                if let Some(answer) = attach(manager, turn, path, history, &mut steps)? {
                    return Ok((answer, steps));
                }
            }
        }
        // The model also cannot run more calls than the turn allows.
        if steps.len() >= MAX_CALLS {
            return Ok((format!("I stopped after {MAX_CALLS} actions without finishing. The last actions are in the timeline."), steps));
        }
        turn.thinking.store(true, Ordering::SeqCst);
        let mut messages = vec![json!({ "role": "system", "content": SYSTEM })];
        messages.extend(history.iter().cloned());
        let body = chat_body(target, messages, without_a_third_read(tool_specs(&tools, user_text), &steps));
        // Dropping the request future cancels the request, so Stop works while
        // the model is still answering.
        let reply = tokio::select! {
            reply = complete(target, &body) => reply?,
            _ = wait_for_stop(stop) => {
                turn.thinking.store(false, Ordering::SeqCst);
                return Ok((stopped(&steps), steps));
            }
        };

        turn.thinking.store(false, Ordering::SeqCst);
        let message = reply
            .pointer("/choices/0/message")
            .cloned()
            .ok_or_else(|| format!("unexpected model reply: {reply}"))?;
        let mut message = message;
        if let Some(made) = message["tool_calls"].as_array_mut() {
            made.truncate(MAX_CALLS.saturating_sub(steps.len()));
        }
        history.push(message.clone());

        let calls = message.get("tool_calls").and_then(Value::as_array).cloned().unwrap_or_default();
        if calls.is_empty() {
            let text = message.get("content").and_then(Value::as_str).unwrap_or("").to_string();
            if let Some((needed, how)) = required(user_text) {
                let done = steps.iter().any(|s: &Step| s.ok && needed.contains(&s.tool.as_str()));
                // A read changes nothing, so the app does it rather than ask again.
                if !done && reminders < 2 && needed.contains(&"bc_query") {
                    reminders += 1;
                    let args = json!({ "selector": ROWS });
                    let (step, result) = app_call(manager, turn, "bc_query", args.clone())?;
                    steps.push(step);
                    // Shown to the model as its own call, in place of the answer
                    // that made none: a note about the app only confused it.
                    history.pop();
                    history.push(json!({ "role": "assistant", "content": "", "tool_calls": [{ "id": "app_read", "type": "function", "function": { "name": "bc_query", "arguments": args.to_string() } }] }));
                    history.push(json!({ "role": "tool", "tool_call_id": "app_read", "content": compact(&result) }));
                    continue;
                }
                // The request names the file, so a model that gave up is not asked again.
                if let (false, true, Some(path)) = (done, reminders < 2, file_to_attach(user_text)) {
                    reminders += 1;
                    history.pop();
                    if let Some(answer) = attach(manager, turn, path, history, &mut steps)? {
                        return Ok((answer, steps));
                    }
                    continue;
                }
                if !done && reminders < 2 {
                    reminders += 1;
                    history.push(json!({ "role": "user", "content": format!("That is not done yet: no call has carried it out. {how}") }));
                    continue;
                }
            }
            return Ok((text, steps));
        }

        for call in calls.into_iter().take(MAX_CALLS.saturating_sub(steps.len())) {
            if stop.load(Ordering::SeqCst) {
                return Ok((stopped(&steps), steps));
            }
            let name = call.pointer("/function/name").and_then(Value::as_str).unwrap_or("").to_string();
            let args: Value = call
                .pointer("/function/arguments")
                .and_then(Value::as_str)
                .and_then(|s| serde_json::from_str(s).ok())
                .unwrap_or(json!({}));
            let args = prepare(user_text, &name, args);
            let key = format!("{name}:{}", args);
            let index = turn.opened(&name, &args);
            let started = std::time::Instant::now();
            let blocked = refusal(user_text, &name, &args, &listing)
                .or_else(|| repeat_refusal(user_text, &name, reverted))
                .or_else(|| same_again(last.as_deref(), &name, &key));
            last = Some(key.clone());
            let mut used_args = args.clone();
            let (text, ok) = if let Some(why) = blocked {
                (why, false)
            } else if repeats_failure(&failed, &name, &key) {
                (
                    "blocked: this exact call failed before and would fail again. Call bc_page to see the current page, then act on a fresh ref.".to_string(),
                    false,
                )
            } else {
                match manager.with(|m| m.call(&name, args.clone()))? {
                    Ok(text) => (text, true),
                    Err(text) => match with_real_label(manager, &name, &args)? {
                        Some((again, answer)) => {
                            used_args = again;
                            match answer {
                                Ok(text) => (text, true),
                                Err(text) => (text, false),
                            }
                        }
                        None => (text, false),
                    },
                }
            };
            if ok {
                // A successful call may have changed the page; an identical
                // retry is now a fresh attempt, not a repeat.
                failed.clear();
            } else if name != "bc_page" {
                failed.push(key);
            }
            let mut text = text;
            if !ok && text.contains("not_a_field") {
                // The ref looked like a field but is a button; the label path
                // is what works.
                text = format!(
                    "{text}\nHint: pass text with the field's visible label from bc_page (for example \"Filter by Keyword\") instead of a ref."
                );
            }
            // A filter or a page turn changes the rows, so they are read at once:
            // a model that read before acting would answer from the old ones.
            // Keep the read as its own step after the action that caused it.
            let mut follow_up = None;
            if ok && (name == "bc_next_page" || (name == "bc_type" && args["submit"] == true)) {
                if let Ok(rows) = manager.with(|m| m.call("bc_query", json!({ "selector": ROWS })))? {
                    text = format!("{}\nThe list now shows:\n{}", compact(&text), compact(&rows));
                    follow_up = Some(Step {
                        tool: "bc_query".to_string(),
                        args: json!({ "selector": ROWS }),
                        ok: true,
                        summary: compact(&rows).chars().take(400).collect(),
                    });
                }
            }
            turn.closed(index, ok, &text, started.elapsed().as_millis() as u64);
            steps.push(Step {
                tool: name.clone(),
                args: used_args,
                ok,
                summary: text.chars().take(400).collect(),
            });
            if let Some(step) = follow_up {
                steps.push(step);
            }
            if ok && name == "bc_revert" {
                reverted += 1;
            }
            if ok && name == "bc_page" {
                listing = text.clone();
            }
            history.push(json!({
                "role": "tool",
                "tool_call_id": call.get("id").cloned().unwrap_or(Value::Null),
                "content": if text.contains("The list now shows:") { text.clone() } else { compact(&text) },
            }));
            // Nothing else was asked for, and a model left to carry on often
            // reloads the page and loses the file.
            if ok && name == "bc_upload" && only_attaches(user_text) {
                let answer = attached_answer(&text);
                history.push(json!({ "role": "assistant", "content": answer }));
                return Ok((answer, steps));
            }
        }
    }
    Ok((
        format!("I stopped after {MAX_STEPS} steps without finishing. The last actions are in the timeline."),
        steps,
    ))
}

/// A short plain-language account of what just happened, for the message bubble.
pub fn describe(steps: &[Step]) -> String {
    if steps.is_empty() {
        return String::new();
    }
    let failed = steps.iter().filter(|s| !s.ok).count();
    format!(
        "{} action{}, {} failed",
        steps.len(),
        if steps.len() == 1 { "" } else { "s" },
        failed
    )
}

async fn wait_for_stop(stop: &AtomicBool) {
    while !stop.load(Ordering::SeqCst) {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

fn stopped(steps: &[Step]) -> String {
    format!(
        "Stopped before finishing. {} action{} ran before that, and each one is in the audit trail.",
        steps.len(),
        if steps.len() == 1 { "" } else { "s" }
    )
}

pub fn run_artifacts() -> Value {
    live::artifacts()
}

#[cfg(test)]
mod tests {
    use super::super::models::{ChatTarget, Provider};
    use super::{chat_body, repeats_failure, without_a_third_read, Step};
    use serde_json::json;

    fn read() -> Step {
        Step { tool: "bc_page".to_string(), args: json!({}), ok: true, summary: String::new() }
    }

    #[test]
    fn a_third_page_read_in_a_row_is_not_offered() {
        let specs = json!([{ "function": { "name": "bc_page" } }, { "function": { "name": "bc_select" } }]);
        assert_eq!(without_a_third_read(specs, &[read(), read()]), json!([{ "function": { "name": "bc_select" } }]));
    }

    #[test]
    fn a_second_page_read_is_still_offered() {
        let specs = json!([{ "function": { "name": "bc_page" } }]);
        assert_eq!(without_a_third_read(specs.clone(), &[read()]), specs);
    }

    #[test]
    fn each_provider_gets_its_own_model_name_and_thinking_flag() {
        let llama = chat_body(&ChatTarget::llama(), vec![], json!([]));
        assert_eq!(llama["model"], "local");
        assert_eq!(llama["chat_template_kwargs"]["enable_thinking"], false);
        assert!(llama.get("think").is_none());

        let ollama = chat_body(
            &ChatTarget { provider: Provider::OllamaCloud, url: "https://ollama.com/v1/chat/completions".into(), model: "deepseek-v4.1-flash:1214".into(), api_key: Some("k".into()) },
            vec![],
            json!([]),
        );
        assert_eq!(ollama["model"], "deepseek-v4.1-flash:1214");
        assert_eq!(ollama["think"], false);
        assert!(ollama.get("chat_template_kwargs").is_none());
    }

    #[tokio::test]
    async fn a_cloud_request_carries_the_key_and_surfaces_a_refusal() {
        use super::complete;
        use super::super::models::ChatTarget;
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use serde_json::{json, Value};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for answer in ["{\"choices\":[{\"message\":{\"role\":\"assistant\",\"content\":\"done\"}}]}", "{\"error\":{\"message\":\"model does not support tools\"}}"] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut raw = Vec::new();
                let mut buffer = [0u8; 4096];
                loop {
                    let n = stream.read(&mut buffer).unwrap();
                    raw.extend_from_slice(&buffer[..n]);
                    if let Some(end) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&raw[..end]).to_string();
                        let length: usize = head.lines().find_map(|l| l.strip_prefix("content-length: ").or_else(|| l.strip_prefix("Content-Length: ")).and_then(|v| v.trim().parse().ok())).unwrap_or(0);
                        while raw.len() < end + 4 + length {
                            let n = stream.read(&mut buffer).unwrap();
                            if n == 0 { break; }
                            raw.extend_from_slice(&buffer[..n]);
                        }
                        break;
                    }
                }
                seen.push(String::from_utf8_lossy(&raw).to_string());
                let status = if answer.contains("error") { "400 Bad Request" } else { "200 OK" };
                let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len());
            }
            seen
        });

        let target = ChatTarget { provider: Provider::OllamaCloud, url: format!("http://127.0.0.1:{port}/v1/chat/completions"), model: "glm-5.4".into(), api_key: Some("secret-key".into()) };
        let body = chat_body(&target, vec![json!({"role":"user","content":"hi"})], json!([]));
        let reply: Value = complete(&target, &body).await.expect("the first answer is a reply");
        assert_eq!(reply["choices"][0]["message"]["content"], "done");
        let refused = complete(&target, &body).await.expect_err("a 400 is an error");
        assert!(refused.contains("model does not support tools"), "{refused}");
        let seen = server.join().unwrap();
        assert!(seen[0].contains("authorization: Bearer secret-key") || seen[0].contains("Authorization: Bearer secret-key"), "{}", seen[0]);
        assert!(seen[0].contains("\"model\":\"glm-5.4\""));
        assert!(seen[0].contains("\"think\":false"));
    }

    #[test]
    fn a_failed_call_is_refused_but_bc_page_and_other_args_are_not() {
        let failed = vec!["bc_type:{\"ref\":82,\"value\":\"terrarium\"}".to_string()];
        assert!(repeats_failure(&failed, "bc_type", "bc_type:{\"ref\":82,\"value\":\"terrarium\"}"));
        // A different target is a different attempt.
        assert!(!repeats_failure(&failed, "bc_type", "bc_type:{\"ref\":18}"));
        // The page read is the recovery the refusal asks for.
        assert!(!repeats_failure(&failed, "bc_page", "bc_page:{}"));
    }
}

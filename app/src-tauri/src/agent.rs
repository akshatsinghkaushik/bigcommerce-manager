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

use super::guard::{compact, prepare, refusal, repeat_refusal, undo_list, OFFERED};
use super::llama::endpoint;
use super::live;
use super::mcp::Manager;

const MAX_STEPS: usize = 12;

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
fn tool_specs(tools: &[Value]) -> Value {
    Value::Array(
        tools
            .iter()
            .filter(|t| t["name"].as_str().is_some_and(|n| OFFERED.contains(&n)))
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

/// Should this call be refused as a repeat of one that already failed? Never
/// the page read: it is the recovery the refusal asks for.
fn repeats_failure(failed: &[String], name: &str, key: &str) -> bool {
    name != "bc_page" && failed.contains(&key.to_string())
}

/// One user turn: model, tools, model again, until it answers, is stopped, or
/// runs out of steps. Whatever ran before a stop is in the manager's audit log.
pub async fn run_turn(
    manager: &Manager,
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
    let content = if earlier.is_empty() { user_text.to_string() } else { format!("{user_text}\n\n{earlier}") };
    history.push(json!({ "role": "user", "content": content }));
    let mut listing = String::new();
    let mut reverted = 0;
    let mut steps = Vec::new();
    // A small model will happily repeat a call that just failed; the same
    // arguments will fail again. Refuse the repeat so it has to re-read.
    let mut failed: Vec<String> = Vec::new();

    for _ in 0..MAX_STEPS {
        if stop.load(Ordering::SeqCst) {
            return Ok((stopped(&steps), steps));
        }
        turn.thinking.store(true, Ordering::SeqCst);
        let mut messages = vec![json!({ "role": "system", "content": SYSTEM })];
        messages.extend(history.iter().cloned());
        let body = json!({
            "model": "local",
            "messages": messages,
            "tools": tool_specs(&tools),
            "tool_choice": "auto",
            "temperature": 0.2,
            // A thinking model spends minutes a turn on these small steps.
            "chat_template_kwargs": { "enable_thinking": false },
        });
        let reply: Value = reqwest::Client::new()
            .post(endpoint("/v1/chat/completions"))
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("the model server is not answering ({e}); start it from the model panel"))?
            .json()
            .await
            .map_err(|e| e.to_string())?;

        turn.thinking.store(false, Ordering::SeqCst);
        let message = reply
            .pointer("/choices/0/message")
            .cloned()
            .ok_or_else(|| format!("unexpected model reply: {reply}"))?;
        history.push(message.clone());

        let calls = message.get("tool_calls").and_then(Value::as_array).cloned().unwrap_or_default();
        if calls.is_empty() {
            let text = message.get("content").and_then(Value::as_str).unwrap_or("").to_string();
            return Ok((text, steps));
        }

        for call in calls {
            if stop.load(Ordering::SeqCst) {
                return Ok((stopped(&steps), steps));
            }
            let name = call.pointer("/function/name").and_then(Value::as_str).unwrap_or("").to_string();
            let args: Value = call
                .pointer("/function/arguments")
                .and_then(Value::as_str)
                .and_then(|s| serde_json::from_str(s).ok())
                .unwrap_or(json!({}));
            let args = prepare(&name, args);
            let key = format!("{name}:{}", args);
            let index = turn.opened(&name, &args);
            let started = std::time::Instant::now();
            let blocked = refusal(user_text, &name, &args, &listing).or_else(|| repeat_refusal(user_text, &name, reverted));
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
                    Err(text) => (text, false),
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
            turn.closed(index, ok, &text, started.elapsed().as_millis() as u64);
            steps.push(Step {
                tool: name.clone(),
                args: args.clone(),
                ok,
                summary: text.chars().take(400).collect(),
            });
            if ok && name == "bc_revert" {
                reverted += 1;
            }
            if ok && name == "bc_page" {
                listing = text.clone();
            }
            history.push(json!({
                "role": "tool",
                "tool_call_id": call.get("id").cloned().unwrap_or(Value::Null),
                "content": compact(&text),
            }));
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
    use super::repeats_failure;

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

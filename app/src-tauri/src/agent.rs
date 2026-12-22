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

use super::llama::SERVER_PORT;
use super::live;
use super::mcp::Manager;

const MAX_STEPS: usize = 12;

const SYSTEM: &str = "You operate the BigCommerce control panel through the tools you are given.\n\n\
Reading is not doing. If the user asks for an action (filter, search, change, create, delete), reading \
the page does not satisfy it: you must call the acting tool (bc_type, bc_click, bc_select, bc_check, \
bc_upload, bc_key). Only skip acting if the page already shows the result you were asked for, and say so.\n\n\
Every number and name in your answer must come from a tool result in this turn. If you did not query \
for it, say you did not. Never estimate a row count you did not read.\n\n\
Read before you act: call bc_page to see the screen as numbered elements, then act on a ref. Refs \
expire whenever the page changes, so take a fresh bc_page after every action. Filters and searches \
are text fields on the page itself (for example \"Filter by Keyword\"): type into one with bc_type \
using its visible label and submit=true, which presses Enter to apply it. Do not click navigation \
or saved-search links to look for them. To read the rows of a list, call bc_query with \
selector table tbody tr; element ids change when the list reloads. Call \
bc_status first if you are unsure where you are. If a tool returns an error, call bc_page again \
before your next action, then retry on the fresh refs: \
stale_ref means the page changed, not_found means the element is not there, and a permission refusal \
means the signed-in account may not do it. A worked example: to filter the products list, call \
bc_type with text \"Filter by Keyword\", value \"terrarium\", submit true, then bc_query with \
selector table tbody tr, then answer with the row count and the product names you saw. If you acted \
but have not read the result, read it first; never answer with a question back to the user. When you \
finish, report the row count and names from \
your last bc_query result and nothing else; do not describe rows you did not see. If you ran out \
of steps before doing the work, say that instead of reporting a result. Confirm with the user \
before publishing, deleting, charging or emailing. To undo text you typed, a checkbox you set or a choice you made earlier \
in this run, call bc_revert with that action's seq from bc_session log. It puts the old value back on the \
page. It does not undo a change that was saved.";

/// MCP tools are already JSON Schema; the OpenAI shape needs them wrapped.
fn tool_specs(tools: &[Value]) -> Value {
    Value::Array(
        tools
            .iter()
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
) -> Result<(String, Vec<Step>), String> {
    let tools = manager.with(|m| m.tools())??;
    turn.reset();
    turn.running.store(true, Ordering::SeqCst);
    let _running = Running(&turn.running);
    history.push(json!({ "role": "user", "content": user_text }));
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
        });
        let reply: Value = reqwest::Client::new()
            .post(format!("http://127.0.0.1:{SERVER_PORT}/v1/chat/completions"))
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
            let key = format!("{name}:{}", args);
            let index = turn.opened(&name, &args);
            let started = std::time::Instant::now();
            let (text, ok) = if repeats_failure(&failed, &name, &key) {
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
            history.push(json!({
                "role": "tool",
                "tool_call_id": call.get("id").cloned().unwrap_or(Value::Null),
                "content": text.chars().take(4000).collect::<String>(),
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

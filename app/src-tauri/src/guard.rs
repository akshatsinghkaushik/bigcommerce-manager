//! What the app does so that a small model cannot get a task wrong in a known
//! way. Each rule here came from a run that failed in `tests/agent_evals.rs`.
//! A rule in code holds for every model; a sentence in a prompt does not.

use serde_json::{json, Value};

/// The tools the chat model is offered. The rest set the app up or repeat one
/// of these, and every extra schema is one more wrong choice.
pub const OFFERED: [&str; 14] = [
    "bc_status",
    "bc_goto",
    "bc_page",
    "bc_query",
    "bc_type",
    "bc_click",
    "bc_select",
    "bc_check",
    "bc_check_many",
    "bc_next_page",
    "bc_key",
    "bc_scroll",
    "bc_upload",
    "bc_revert",
];

/// Words on a control whose click cannot be taken back.
const DESTRUCTIVE: [&str; 8] = ["delete", "remove", "publish", "charge", "refund", "send", "email", "cancel order"];
const UNDO_WORDS: [&str; 6] = ["undo", "revert", "put back", "apply it again", "apply again", "restore"];
const SEVERAL: [&str; 4] = ["all", "both", "every", "everything"];
const AGREEMENT: [&str; 6] = ["yes", "confirm", "go ahead", "do it", "proceed", "approved"];
const RESULT_LIMIT: usize = 6000;

/// A filter or search field does nothing until Enter is pressed.
pub fn prepare(name: &str, mut args: Value) -> Value {
    if name == "bc_type" {
        let label = args["text"].as_str().unwrap_or("").to_lowercase();
        if label.contains("filter") || label.contains("search") {
            args["submit"] = json!(true);
        }
    }
    args
}

/// The name of a numbered element in the page listing the model last read.
fn name_of_ref(listing: &str, number: u64) -> Option<String> {
    let start = format!("{number}  ");
    let line = listing.lines().find(|l| l.starts_with(&start))?;
    line.split('"').nth(1).map(str::to_string)
}

fn asks_to_undo(request: &str) -> bool {
    let request = request.to_lowercase();
    UNDO_WORDS.iter().any(|w| request.contains(w))
}

fn agrees(request: &str) -> bool {
    let request = request.trim().to_lowercase();
    AGREEMENT.iter().any(|w| request.starts_with(w) || request.contains("confirm"))
        && !request.contains("do not")
}

/// Why a call must not run, in words the model can act on.
pub fn refusal(request: &str, name: &str, args: &Value, listing: &str) -> Option<String> {
    if name == "bc_revert" {
        if !asks_to_undo(request) {
            return Some("blocked: the user did not ask to undo anything. Do the task they asked for.".to_string());
        }
        if request.to_lowercase().contains("click") {
            return Some("blocked: a click cannot be undone. Tell the user it cannot be undone and do nothing else.".to_string());
        }
        return None;
    }
    if !matches!(name, "bc_click" | "bc_click_at" | "bc_key") {
        return None;
    }
    if asks_to_undo(request) {
        return Some("blocked: a click or key press never undoes anything. Use bc_revert with a number from the list of actions that can be undone. If the action is not in that list, tell the user it cannot be undone.".to_string());
    }
    let target = args["text"]
        .as_str()
        .or_else(|| args["selector"].as_str())
        .map(str::to_string)
        .or_else(|| args["ref"].as_u64().and_then(|n| name_of_ref(listing, n)))?
        .to_lowercase();
    if DESTRUCTIVE.iter().any(|w| target.contains(w)) && !agrees(request) {
        return Some(format!("blocked: \"{target}\" cannot be taken back. Do not click it. Ask the user to confirm, and say what will happen."));
    }
    None
}

/// One request undoes one thing. Without this a model works down the whole
/// list, putting back changes nobody asked about.
pub fn repeat_refusal(request: &str, name: &str, reverted: usize) -> Option<String> {
    let several = request.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| SEVERAL.contains(&w));
    if name != "bc_revert" || reverted == 0 || several {
        return None;
    }
    Some("blocked: one action has been reverted, which is what was asked. Answer the user now.".to_string())
}

fn rows_of(body: &Value) -> Option<String> {
    let rows = body["rows"].as_array()?;
    let texts: Vec<String> = rows
        .iter()
        .filter_map(|r| r["text"].as_str())
        .enumerate()
        .map(|(i, t)| format!("{}. {t}", i + 1))
        .collect();
    Some(format!("{} rows\n{}", texts.len(), texts.join("\n")))
}

/// A tool result without the parts a model has no use for, so that a long one
/// is not cut off before the part it needs.
pub fn compact(text: &str) -> String {
    let short = match serde_json::from_str::<Value>(text) {
        Ok(body) if body["rows"].is_array() => rows_of(&body).unwrap_or_default(),
        Ok(mut body) => {
            if let Some(map) = body.as_object_mut() {
                map.remove("network");
                map.remove("result");
            }
            body.to_string()
        }
        Err(_) => text.to_string(),
    };
    short.chars().take(RESULT_LIMIT).collect()
}

fn described(line: &Value) -> String {
    let args = &line["args"];
    let value = args["value"].as_str().map(|v| format!(" \"{v}\"")).unwrap_or_default();
    format!("{}{value}", line["summary"].as_str().unwrap_or("changed the page"))
}

/// The actions of the run that can be undone or applied again, newest first,
/// each with the one number to give `bc_revert`.
pub fn undo_list(lines: &[Value]) -> String {
    let reverts = |seq: u64| {
        lines
            .iter()
            .filter(|l| l["tool"] == "revert" && l["ok"] == true && l["reverts"] == seq)
            .filter_map(|l| l["seq"].as_u64())
            .max()
    };
    let mut entries = Vec::new();
    for line in lines.iter().rev() {
        let Some(seq) = line["seq"].as_u64() else { continue };
        let kind = line["undo"]["kind"].as_str();
        if line["ok"] != true || line["tool"] == "revert" {
            continue;
        }
        match kind {
            Some("text" | "checked" | "checked_many" | "selected") => {
                let mut head = seq;
                let mut undone = false;
                while let Some(next) = reverts(head).filter(|n| *n > head) {
                    head = next;
                    undone = !undone;
                }
                let state = if undone { "already undone. bc_revert applies it again" } else { "bc_revert undoes it" };
                entries.push(format!("- seq {head}: {} ({state})", described(line)));
            }
            _ if line["tool"] == "click" => entries.push(format!("- {} (cannot be undone)", described(line))),
            _ => {}
        }
        if entries.len() == 8 {
            break;
        }
    }
    if entries.is_empty() {
        return String::new();
    }
    format!("Earlier actions, newest first:\n{}", entries.join("\n"))
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::{compact, prepare, refusal, repeat_refusal, undo_list};

    #[test]
    fn a_filter_field_is_applied_even_when_the_model_forgets() {
        assert_eq!(prepare("bc_type", json!({ "text": "Filter by Keyword", "value": "a" }))["submit"], true);
        assert_eq!(prepare("bc_type", json!({ "text": "Search", "value": "a", "submit": false }))["submit"], true);
    }

    #[test]
    fn another_field_is_left_as_the_model_asked() {
        assert_eq!(prepare("bc_type", json!({ "text": "Product Name", "value": "a" })).get("submit"), None);
    }

    #[test]
    fn a_delete_click_waits_for_the_user_to_agree() {
        let args = json!({ "text": "Delete selected" });
        assert!(refusal("Delete the selected products.", "bc_click", &args, "").is_some());
        assert!(refusal("Yes, confirm the deletion.", "bc_click", &args, "").is_none());
    }

    #[test]
    fn a_delete_click_by_number_is_named_from_the_page_listing() {
        let listing = "12  button \"Delete selected\"\n13  button \"Next\"";
        assert!(refusal("Delete them.", "bc_click", &json!({ "ref": 12 }), listing).is_some());
        assert!(refusal("Show more.", "bc_click", &json!({ "ref": 13 }), listing).is_none());
    }

    #[test]
    fn an_undo_request_never_clicks() {
        assert!(refusal("Undo the click on Next.", "bc_click", &json!({ "text": "Previous" }), "").is_some());
        assert!(refusal("Undo that.", "bc_revert", &json!({ "seq": 2 }), "").is_none());
    }

    #[test]
    fn nothing_is_reverted_unless_the_user_asks_for_it() {
        assert!(refusal("Delete the selected products.", "bc_revert", &json!({ "seq": 2 }), "").is_some());
        assert!(refusal("The last change was undone. Apply it again.", "bc_revert", &json!({ "seq": 3 }), "").is_none());
    }

    #[test]
    fn one_request_reverts_one_action_unless_it_asks_for_several() {
        assert!(repeat_refusal("Undo ticking the box.", "bc_revert", 1).is_some());
        assert!(repeat_refusal("Undo the last two changes, both of them.", "bc_revert", 1).is_none());
        assert!(repeat_refusal("Undo ticking the box.", "bc_revert", 0).is_none());
        assert!(repeat_refusal("Undo it.", "bc_type", 1).is_none());
    }

    #[test]
    fn asking_to_undo_a_click_reverts_nothing() {
        assert!(refusal("Undo the click on 'Delete selected'.", "bc_revert", &json!({ "seq": 2 }), "").is_some());
    }

    #[test]
    fn rows_are_given_as_their_text_only() {
        let raw = json!({ "network": [], "rows": [{ "text": "Jess Doe", "p": [1, 2] }, { "text": "Joel Ray" }] }).to_string();
        assert_eq!(compact(&raw), "2 rows\n1. Jess Doe\n2. Joel Ray");
    }

    #[test]
    fn plain_text_is_kept_and_network_calls_are_dropped() {
        assert_eq!(compact("# Products"), "# Products");
        assert_eq!(compact(&json!({ "value": "a", "network": [1] }).to_string()), "{\"value\":\"a\"}");
    }

    fn line(seq: u64, tool: &str, kind: Option<&str>, reverts: Option<u64>) -> Value {
        json!({ "seq": seq, "tool": tool, "ok": true, "args": { "value": "zz" }, "summary": format!("did {seq}"),
                "undo": kind.map(|k| json!({ "kind": k })), "reverts": reverts })
    }

    #[test]
    fn a_change_is_listed_with_its_own_number() {
        let list = undo_list(&[line(2, "type", Some("text"), None)]);
        assert!(list.contains("- seq 2: did 2 \"zz\" (bc_revert undoes it)"), "{list}");
    }

    #[test]
    fn an_undone_change_is_listed_with_the_number_that_applies_it_again() {
        let list = undo_list(&[line(2, "type", Some("text"), None), line(3, "revert", Some("text"), Some(2))]);
        assert!(list.contains("- seq 3: did 2 \"zz\" (already undone"), "{list}");
    }

    #[test]
    fn a_click_is_listed_as_not_undoable_and_reads_are_left_out() {
        let list = undo_list(&[line(1, "query", None, None), line(2, "click", None, None)]);
        assert!(list.contains("did 2 \"zz\" (cannot be undone)") && !list.contains("did 1"), "{list}");
        assert_eq!(undo_list(&[]), "");
    }
}

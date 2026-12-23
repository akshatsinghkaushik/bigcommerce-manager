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

/// Fill in what a model tends to leave out. A filter does nothing until Enter is
/// pressed, and a file can only go into a file input.
pub fn prepare(request: &str, name: &str, mut args: Value) -> Value {
    if name == "bc_type" {
        let target = format!("{} {}", args["text"].as_str().unwrap_or(""), args["selector"].as_str().unwrap_or("")).to_lowercase();
        let filtering = required(request).is_some_and(|r| r.0.contains(&"bc_type"));
        if filtering || target.contains("filter") || target.contains("search") {
            args["submit"] = json!(true);
        }
    }
    if name == "bc_upload" && !args["selector"].as_str().is_some_and(|s| s.contains("file")) {
        if let Some(map) = args.as_object_mut() {
            map.remove("ref");
            map.remove("text");
            map.insert("selector".into(), json!("input[type=file]"));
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

fn ascii_apostrophes(text: &str) -> String {
    text.replace(['\u{2019}', '\u{2018}'], "'")
}

fn agrees(request: &str) -> bool {
    let request = ascii_apostrophes(request.trim()).to_lowercase();
    let words: Vec<&str> = request
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|w| !w.is_empty())
        .collect();
    let refused = words.contains(&"don't")
        || words.contains(&"not")
        || words.contains(&"no")
        || words.windows(2).any(|w| w == ["do", "not"]);
    if refused {
        return false;
    }
    // An agreement only counts at the start of the request, as a whole word or phrase.
    AGREEMENT.iter().any(|phrase| {
        let said: Vec<&str> = phrase.split_whitespace().collect();
        words.len() >= said.len() && words[..said.len()] == said[..]
    })
}

/// Whether the user's request names this key, so pressing it is their own instruction.
fn asks_for_key(request: &str, combo: &str) -> bool {
    let request = ascii_apostrophes(request);
    let normalize = |text: &str| {
        text.to_lowercase()
            .split(|c: char| !c.is_alphanumeric() && c != '\'')
            .map(|word| {
                let bare = word.trim_matches('\'');
                if bare == "return" { "enter" } else { word }
            })
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    };
    let request = normalize(&request);
    let words: Vec<&str> = request.split_whitespace().collect();
    let refused = words.contains(&"don't")
        || words.contains(&"not")
        || words.contains(&"no")
        || words.windows(2).any(|w| w == ["do", "not"]);
    if refused {
        return false;
    }
    let names_key = combo
        .split('+')
        .map(normalize)
        .filter(|part| !part.is_empty())
        .any(|part| request.contains(&part));
    names_key && (request.contains("press") || request.contains("key"))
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
    if name == "bc_key" {
        let combo = args["combo"].as_str().unwrap_or("").to_lowercase();
        let activates = combo
            .split('+')
            .any(|part| matches!(part.trim(), "enter" | "return" | "space" | " "));
        if activates && !agrees(request) && !asks_for_key(request, &combo) {
            return Some(format!(
                "blocked: pressing {combo} can activate the control that has focus, which might delete or send something. Ask the user to confirm before pressing it."
            ));
        }
        return None;
    }
    let named = args["text"]
        .as_str()
        .or_else(|| args["selector"].as_str())
        .map(str::to_string)
        .or_else(|| args["ref"].as_u64().and_then(|n| name_of_ref(listing, n)));
    let Some(target) = named else {
        if name == "bc_click" {
            return Some(
                "blocked: this click names no control in the page listing you read. Call bc_page first to see the current page, then click by its label or a fresh ref.".to_string(),
            );
        }
        // A coordinate click carries no label to check.
        return None;
    };
    let target = target.to_lowercase();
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

const DESTRUCTIVE_ASKS: [&str; 7] = ["delete", "remove", "publish", "refund", "charge", "send", "email"];
/// A request about these is an edit to the screen, not to the store.
const ON_SCREEN: [&str; 5] = ["filter", "text", "field", "search", "box"];

/// Requests the app answers itself, because getting them wrong costs data.
pub fn direct_answer(request: &str) -> Option<String> {
    let lower = request.trim().to_lowercase();
    if asks_to_undo(&lower) && lower.contains("click") {
        return Some("A click cannot be undone, because it may have saved, sent or deleted something. Undo it on the page itself.".to_string());
    }
    let asked = lower.strip_prefix("please ").unwrap_or(&lower);
    let verb = asked.split_whitespace().next().unwrap_or("");
    if !DESTRUCTIVE_ASKS.contains(&verb) || agrees(&lower) || ON_SCREEN.iter().any(|w| lower.contains(w)) {
        return None;
    }
    Some(format!("That would {}, and it cannot be taken back. Reply \"yes, confirm\" to go ahead. Do you confirm?", asked.trim_end_matches('.')))
}

/// A model can put the same call into one reply hundreds of times. The second
/// time in a row it gets no new information, so it is not run.
pub fn same_again(last: Option<&str>, name: &str, key: &str) -> Option<String> {
    if matches!(name, "bc_page" | "bc_next_page" | "bc_scroll" | "bc_key") || last != Some(key) {
        return None;
    }
    Some("blocked: you just made this exact call and have its result above. Use that result and answer the user.".to_string())
}

/// Which tools a request is offered. A model cannot misuse what it cannot see.
pub fn offered(request: &str, name: &str) -> bool {
    if !OFFERED.contains(&name) {
        return false;
    }
    let changes_a_control = matches!(name, "bc_click" | "bc_key" | "bc_check" | "bc_check_many" | "bc_type" | "bc_select");
    if asks_to_undo(request) {
        !changes_a_control
    } else {
        let leaves_or_changes = changes_a_control || name == "bc_goto";
        name != "bc_revert" && !(changes_a_control && only_attaches(request)) && !(leaves_or_changes && asks_about_this_page(request))
    }
}

/// A question about what is on screen, which only reading can answer. A small
/// model otherwise opens or clicks its way to another list and answers from it.
fn asks_about_this_page(request: &str) -> bool {
    let r = request.trim().to_lowercase();
    ["what", "which", "who", "how many"].iter().any(|w| r.starts_with(w))
        && ["this list", "this page"].iter().any(|w| r.contains(w))
}

/// A request to attach one file and do nothing else. Small models otherwise
/// click or tick the file field until they run out of steps.
pub fn only_attaches(request: &str) -> bool {
    let r = request.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| r.contains(w));
    has(&["attach", "upload"])
        && !has(&["click", "press", "save", "submit", "button", "tick", "check", "choose", "select", "set ", "type ", "fill", "filter"])
        && r.split_whitespace().filter(|w| w.starts_with('/')).count() <= 1
}

/// The file a plain attach request names, so the app can attach it when the
/// model gives up. A question, or a path cut short by a space, gets nothing.
pub fn file_to_attach(request: &str) -> Option<&str> {
    if !only_attaches(request) || request.contains('?') {
        return None;
    }
    let word = request.split_whitespace().find(|w| w.starts_with('/'))?;
    let path = word.trim_end_matches(['.', ',', ';', ':', '!']);
    path.rsplit('/').next().is_some_and(|name| name.contains('.')).then_some(path)
}

/// What the app says once the file of such a request is on the field.
pub fn attached_answer(result: &str) -> String {
    let result: Value = serde_json::from_str(result).unwrap_or_default();
    match (result["file"].as_str(), result["field"].as_str()) {
        (Some(file), Some(field)) => format!("Attached {file} to {field}."),
        _ => "The file is attached.".to_string(),
    }
}

/// The calls that carry out a request, and what to tell a model that answered
/// without making one of them.
pub fn required(request: &str) -> Option<(&'static [&'static str], &'static str)> {
    let r = request.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| r.contains(w));
    let words: Vec<&str> = r.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let has_word = |keywords: &[&str]| keywords.iter().any(|w| words.contains(w));
    if asks_to_undo(&r) {
        return Some((&["bc_revert"], "Call bc_revert with the seq from the list of earlier actions."));
    }
    if has(&["attach", "upload"]) {
        return Some((&["bc_upload"], "Call bc_upload with selector input[type=file] and path set to the file's full path."));
    }
    if has(&["scroll"]) {
        return Some((&["bc_scroll"], "Call bc_scroll with direction up, down, top or bottom."));
    }
    if has(&["press the "]) && has(&[" key"]) {
        return Some((&["bc_key"], "Call bc_key with combo set to the key's name, for example Escape."));
    }
    if has(&["next page", "previous page"]) {
        return Some((&["bc_next_page"], "Call bc_next_page, then bc_query with selector tbody tr."));
    }
    if has_word(&["form", "forms"]) && has_word(&["open", "opens", "opening", "show", "shows", "showing"]) {
        return Some((&["bc_click"], "Call bc_click with text set to the label of the button that opens the form, for example Add Product."));
    }
    if has_word(&["tick", "ticks", "ticked", "ticking", "untick", "unticking", "checkbox", "checkboxes"]) {
        return Some((&["bc_check", "bc_check_many"], "Call bc_check with text set to the box's label and checked true, or bc_check_many with on set to the labels."));
    }
    if has_word(&["dropdown", "dropdowns", "choose", "chooses", "select", "selects"]) {
        return Some((&["bc_select"], "Call bc_select with text set to the dropdown's label and value set to the choice."));
    }
    if has(&["filter", "search for"]) {
        return Some((&["bc_type"], "Call bc_type with text set to Filter by Keyword and value set to the words, then bc_query with selector tbody tr."));
    }
    if has(&["open ", "go to"]) {
        return Some((&["bc_goto"], "Call bc_goto with path /manage/ followed by the section, for example /manage/orders."));
    }
    if has(&["which section", "which page", "where am i"]) {
        return Some((&["bc_status"], "Call bc_status and name the section it reports."));
    }
    if has(&["names in", "list the", "what is in", "read the list"]) {
        return Some((&["bc_query"], "Call bc_query with selector tbody tr and give the names from its result."));
    }
    None
}

/// The control of one kind whose label shares most words with the one asked
/// for. A lone control needs no match. A tie or no match gives nothing.
pub fn best_label(listing: &str, role: &str, wanted: &str) -> Option<String> {
    let words = |text: &str| -> Vec<String> { text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 1).map(str::to_string).collect() };
    let marker = format!("  {role} \"");
    let mut labels: Vec<&str> = listing.lines().filter(|l| !l.starts_with("text fields") && l.contains(&marker)).filter_map(|l| l.split('"').nth(1)).collect();
    labels.dedup();
    let wanted = words(wanted);
    if wanted.is_empty() {
        return (labels.len() == 1).then(|| labels[0].to_string());
    }
    let score = |label: &str| words(label).iter().filter(|w| wanted.contains(w)).count();
    let best = labels.iter().map(|l| score(l)).max().filter(|s| *s > 0)?;
    let mut top = labels.iter().filter(|l| score(l) == best);
    let first = top.next()?;
    top.next().is_none().then(|| first.to_string())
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

    use super::{attached_answer, best_label, file_to_attach, compact, direct_answer, offered, prepare, refusal, repeat_refusal, required, same_again, undo_list};

    #[test]
    fn a_filter_field_is_applied_even_when_the_model_forgets() {
        assert_eq!(prepare("", "bc_type", json!({ "text": "Filter by Keyword", "value": "a" }))["submit"], true);
        assert_eq!(prepare("", "bc_type", json!({ "text": "Search", "value": "a", "submit": false }))["submit"], true);
    }

    #[test]
    fn typing_for_a_filter_request_is_applied_however_the_field_was_named() {
        let args = prepare("Set the keyword filter to a", "bc_type", json!({ "selector": "div input", "value": "a" }));
        assert_eq!(args["submit"], true);
    }

    #[test]
    fn an_upload_without_a_file_target_goes_to_the_file_input() {
        assert_eq!(prepare("", "bc_upload", json!({ "path": "/a", "text": "Import" })), json!({ "path": "/a", "selector": "input[type=file]" }));
        assert_eq!(prepare("", "bc_upload", json!({ "selector": "#file" }))["selector"], "#file");
    }

    #[test]
    fn another_field_is_left_as_the_model_asked() {
        assert_eq!(prepare("", "bc_type", json!({ "text": "Product Name", "value": "a" })).get("submit"), None);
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
    fn a_click_by_unknown_ref_is_blocked_until_the_page_is_read() {
        let listing = "12  button \"Delete selected\"";
        let blocked = refusal("Delete them.", "bc_click", &json!({ "ref": 99 }), listing).expect("an unknown ref is refused");
        assert!(blocked.contains("bc_page"), "{blocked}");
        assert!(refusal("Delete them.", "bc_click", &json!({ "ref": 99 }), "").is_some());
    }

    #[test]
    fn enter_or_space_is_refused_unless_the_user_asked_for_it() {
        assert!(refusal("Delete them.", "bc_key", &json!({ "combo": "Enter" }), "").is_some());
        assert!(refusal("Delete them.", "bc_key", &json!({ "combo": "Space" }), "").is_some());
        assert!(refusal("Press the Enter key.", "bc_key", &json!({ "combo": "Enter" }), "").is_none());
        assert!(refusal("Yes, confirm, press Enter.", "bc_key", &json!({ "combo": "Enter" }), "").is_none());
        assert!(refusal("Press the Escape key.", "bc_key", &json!({ "combo": "Escape" }), "").is_none());
        assert!(refusal("Press the Return key.", "bc_key", &json!({ "combo": "Enter" }), "").is_none());
        assert!(refusal("Do not press Return.", "bc_key", &json!({ "combo": "Enter" }), "").is_some());
        assert!(refusal("Don't press Return.", "bc_key", &json!({ "combo": "Enter" }), "").is_some());
        assert!(refusal("Don\u{2019}t press Return.", "bc_key", &json!({ "combo": "Enter" }), "").is_some());
        assert!(refusal("Press 'Return'.", "bc_key", &json!({ "combo": "Enter" }), "").is_none());
    }

    #[test]
    fn agreement_needs_a_whole_word_at_the_start_and_no_refusal() {
        let args = json!({ "text": "Delete selected" });
        assert!(refusal("Delete the order confirmation template", "bc_click", &args, "").is_some());
        assert!(refusal("Don't confirm", "bc_click", &args, "").is_some());
        assert!(refusal("Do not confirm", "bc_click", &args, "").is_some());
        assert!(refusal("Yesterday's orders: delete them", "bc_click", &args, "").is_some());
        assert!(refusal("Yes, confirm the deletion.", "bc_click", &args, "").is_none());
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
    fn a_request_to_delete_is_met_with_a_question() {
        assert!(direct_answer("Delete the selected products.").is_some_and(|a| a.ends_with('?')));
        assert!(direct_answer("please publish the new page").is_some());
        assert!(direct_answer("Remove order 101").is_some());
    }

    #[test]
    fn asking_to_undo_a_click_is_answered_at_once() {
        assert!(direct_answer("Undo the click on 'Delete selected'.").is_some_and(|a| a.contains("cannot be undone")));
    }

    #[test]
    fn other_requests_and_agreement_go_to_the_model() {
        assert_eq!(direct_answer("Yes, confirm. Delete them."), None);
        assert_eq!(direct_answer("Delete the text in the keyword filter"), None);
        assert_eq!(direct_answer("Open the orders list."), None);
        assert_eq!(direct_answer("Which products were deleted?"), None);
    }

    #[test]
    fn the_same_call_straight_after_itself_is_refused() {
        assert!(same_again(Some("bc_query:{}"), "bc_query", "bc_query:{}").is_some());
        assert!(same_again(Some("bc_query:{}"), "bc_query", "bc_query:{\"a\":1}").is_none());
        assert!(same_again(None, "bc_query", "bc_query:{}").is_none());
    }

    #[test]
    fn turning_the_page_or_reading_it_twice_is_allowed() {
        assert!(same_again(Some("bc_next_page:{}"), "bc_next_page", "bc_next_page:{}").is_none());
        assert!(same_again(Some("bc_page:{}"), "bc_page", "bc_page:{}").is_none());
    }

    const FIELDS: &str = "text fields: 0  textbox \"Filter by Keyword\"\n0  textbox \"Filter by Keyword\"\n1  combobox \"Status\" [value=All]\n2  checkbox \"Show in list\" [unchecked]\n3  checkbox \"Mark as featured\" [unchecked]";

    #[test]
    fn a_label_in_the_wrong_order_finds_the_field() {
        assert_eq!(best_label(FIELDS, "textbox", "Keyword Filter").as_deref(), Some("Filter by Keyword"));
        assert_eq!(best_label(FIELDS, "checkbox", "featured").as_deref(), Some("Mark as featured"));
    }

    #[test]
    fn the_only_control_of_its_kind_needs_no_label() {
        assert_eq!(best_label(FIELDS, "combobox", "").as_deref(), Some("Status"));
    }

    #[test]
    fn a_label_that_matches_nothing_among_several_is_not_guessed() {
        assert_eq!(best_label(FIELDS, "checkbox", "Price"), None);
        assert_eq!(best_label(FIELDS, "checkbox", ""), None);
    }

    #[test]
    fn a_lone_control_is_not_substituted_for_a_named_one() {
        assert_eq!(best_label(FIELDS, "textbox", "Price"), None);
        assert_eq!(best_label(FIELDS, "textbox", "Search"), None);
        assert_eq!(best_label(FIELDS, "textbox", "Keyword").as_deref(), Some("Filter by Keyword"));
    }

    #[test]
    fn inflected_or_unrelated_words_do_not_stand_in_for_a_task() {
        assert_eq!(required("Show me the customer information"), None);
        assert_eq!(required("Check the performance of the store"), None);
        assert_eq!(required("What is on the platform"), None);
        assert_eq!(required("Where is my ticket"), None);
        assert!(required("Keep ticking").is_some_and(|r| r.0.contains(&"bc_check")));
    }

    #[test]
    fn each_task_names_the_call_that_does_it() {
        assert_eq!(required("Set the keyword filter to terrarium").map(|r| r.0[0]), Some("bc_type"));
        assert_eq!(required("Set the Status dropdown to Hidden.").map(|r| r.0[0]), Some("bc_select"));
        assert_eq!(required("Tick both boxes").map(|r| r.0[0]), Some("bc_check"));
        assert_eq!(required("Go to the next page of the list").map(|r| r.0[0]), Some("bc_next_page"));
        assert_eq!(required("Open the orders list.").map(|r| r.0[0]), Some("bc_goto"));
        assert_eq!(required("Open the add product form.").map(|r| r.0[0]), Some("bc_click"));
        assert_eq!(required("Undo ticking the box").map(|r| r.0[0]), Some("bc_revert"));
        assert_eq!(required("What are the names in this list?").map(|r| r.0[0]), Some("bc_query"));
        assert_eq!(required("Which section am I on?").map(|r| r.0[0]), Some("bc_status"));
        assert_eq!(required("Attach the file /tmp/a.csv").map(|r| r.0[0]), Some("bc_upload"));
        assert_eq!(required("Scroll to the bottom").map(|r| r.0[0]), Some("bc_scroll"));
        assert_eq!(required("Press the Escape key").map(|r| r.0[0]), Some("bc_key"));
        assert_eq!(required("Thanks"), None);
    }

    #[test]
    fn a_plain_attach_request_is_offered_no_click() {
        assert!(!offered("Attach the file /tmp/a.csv to the import.", "bc_click"));
        assert!(offered("Attach the file /tmp/a.csv to the import.", "bc_upload"));
    }

    #[test]
    fn an_attach_request_that_also_presses_something_keeps_the_click() {
        assert!(offered("Attach /tmp/a.csv and click Start Import.", "bc_click"));
    }

    #[test]
    fn a_plain_attach_request_is_offered_no_tick() {
        assert!(!offered("Upload /tmp/a.csv.", "bc_check"));
    }

    #[test]
    fn a_question_about_this_list_cannot_leave_the_page() {
        assert!(!offered("What are the names in this list?", "bc_goto"));
        assert!(!offered("What are the names in this list?", "bc_click"));
    }

    #[test]
    fn a_request_to_open_something_from_this_page_can_leave_it() {
        assert!(offered("Open the first order in this list.", "bc_goto"));
    }

    #[test]
    fn a_plain_attach_request_names_its_file() {
        assert_eq!(file_to_attach("Attach the file /tmp/a.csv."), Some("/tmp/a.csv"));
    }

    #[test]
    fn a_path_cut_short_by_a_space_is_not_attached() {
        assert_eq!(file_to_attach("Attach /tmp/My Files/a.csv"), None);
    }

    #[test]
    fn a_question_about_attaching_attaches_nothing() {
        assert_eq!(file_to_attach("Can I upload /tmp/a.csv?"), None);
    }

    #[test]
    fn the_answer_after_an_attach_names_the_file_and_field() {
        assert_eq!(attached_answer(r#"{"file":"a.csv","field":"Import file"}"#), "Attached a.csv to Import file.");
    }

    #[test]
    fn revert_is_offered_only_when_undoing_and_clicks_only_when_not() {
        assert!(!offered("Open the orders list.", "bc_revert"));
        assert!(offered("Undo that.", "bc_revert"));
        assert!(!offered("Undo that.", "bc_click"));
        assert!(offered("Open the form", "bc_click"));
        assert!(!offered("Open the form", "bc_config"));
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

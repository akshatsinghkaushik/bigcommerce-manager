//! The chats a person has had with the agent, and which actions belong to each.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const NEW_TITLE: &str = "New chat";
const TITLE_LENGTH: usize = 48;

#[derive(Clone, Deserialize, Serialize)]
pub struct Message {
    pub who: String,
    pub text: String,
}

/// One recorded action: the run it happened in and its number there.
#[derive(Clone, Deserialize, Serialize, PartialEq, Debug)]
pub struct ActionRef {
    pub run: String,
    pub seq: u64,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Chat {
    pub id: u64,
    pub title: String,
    pub messages: Vec<Message>,
    /// What the model has been told, so a chat carries on where it stopped.
    pub history: Vec<Value>,
    pub actions: Vec<ActionRef>,
}

impl Chat {
    fn new(id: u64) -> Self {
        Self { id, title: NEW_TITLE.to_string(), messages: Vec::new(), history: Vec::new(), actions: Vec::new() }
    }

    fn is_empty(&self) -> bool {
        self.messages.is_empty() && self.actions.is_empty()
    }
}

#[derive(Deserialize, Serialize)]
pub struct Chats {
    active: u64,
    /// Newest first.
    chats: Vec<Chat>,
}

impl Default for Chats {
    fn default() -> Self {
        Self { active: 1, chats: vec![Chat::new(1)] }
    }
}

fn file(root: &Path) -> PathBuf {
    root.join("chats.json")
}

impl Chats {
    /// The saved chats. A missing or unreadable file starts afresh, and an
    /// unreadable one is kept aside so nothing is lost by saving over it.
    pub fn load(root: &Path) -> Self {
        let path = file(root);
        let raw = match std::fs::read_to_string(&path) {
            Ok(raw) => raw,
            // Only a missing file is a fresh start; anything else unreadable
            // (bad UTF-8, a temporary read error) is kept aside before saving
            // over it.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            Err(_) => {
                let _ = std::fs::rename(&path, root.join("chats.unreadable.json"));
                return Self::default();
            }
        };
        match serde_json::from_str::<Chats>(&raw) {
            Ok(chats) if !chats.chats.is_empty() => chats,
            _ => {
                let _ = std::fs::rename(&path, root.join("chats.unreadable.json"));
                Self::default()
            }
        }
    }

    pub fn save(&self, root: &Path) -> Result<(), String> {
        std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
        let part = root.join("chats.part");
        std::fs::write(&part, serde_json::to_string(self).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        std::fs::rename(part, file(root)).map_err(|e| e.to_string())
    }

    pub fn active_id(&self) -> u64 {
        self.active
    }

    pub fn active(&self) -> &Chat {
        self.chats.iter().find(|c| c.id == self.active).unwrap_or(&self.chats[0])
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Chat> {
        self.chats.iter_mut().find(|c| c.id == id)
    }

    /// Start a chat and make it the current one. An unused chat is reused, so
    /// pressing the button twice does not leave empty chats behind.
    pub fn create(&mut self) -> u64 {
        if let Some(empty) = self.chats.iter().find(|c| c.is_empty()) {
            self.active = empty.id;
            return self.active;
        }
        let id = self.chats.iter().map(|c| c.id).max().unwrap_or(0) + 1;
        self.chats.insert(0, Chat::new(id));
        self.active = id;
        id
    }

    pub fn select(&mut self, id: u64) -> Result<(), String> {
        if !self.chats.iter().any(|c| c.id == id) {
            return Err(format!("chat {id} is not in the list"));
        }
        self.active = id;
        Ok(())
    }

    /// Record a message. The first thing the user says names the chat.
    pub fn say(&mut self, id: u64, who: &str, text: &str) {
        let Some(chat) = self.get_mut(id) else { return };
        if who == "user" && chat.title == NEW_TITLE {
            let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
            let short: String = line.chars().take(TITLE_LENGTH).collect();
            chat.title = if short.len() < line.len() { format!("{}...", short.trim_end()) } else { short };
        }
        chat.messages.push(Message { who: who.to_string(), text: text.to_string() });
    }

    pub fn summary(&self) -> Value {
        json!({
            "active": self.active,
            "chats": self.chats.iter().map(|c| json!({ "id": c.id, "title": c.title, "actions": c.actions.len() })).collect::<Vec<_>>(),
            "messages": self.active().messages,
        })
    }
}

/// The recorded lines of a chat's actions, oldest first, with every revert of
/// them. `read` returns the lines of one run.
pub fn lines_of(actions: &[ActionRef], read: impl Fn(&str) -> Vec<Value>) -> Vec<Value> {
    let mut runs: Vec<&str> = Vec::new();
    for action in actions {
        if !runs.contains(&action.run.as_str()) {
            runs.push(&action.run);
        }
    }
    let mut found = Vec::new();
    for run in runs {
        let mut mine: Vec<u64> = actions.iter().filter(|a| a.run == run).map(|a| a.seq).collect();
        for mut line in read(run) {
            let seq = line["seq"].as_u64().unwrap_or(0);
            let reverts_mine = line["reverts"].as_u64().is_some_and(|r| mine.contains(&r));
            if reverts_mine {
                mine.push(seq);
            }
            if mine.contains(&seq) {
                line["run"] = json!(run);
                found.push(line);
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use serde_json::{json, Value};

    use super::{lines_of, ActionRef, Chats};

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bcm-chats-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_first_start_has_one_empty_chat() {
        let chats = Chats::load(&scratch("first"));
        assert_eq!(chats.summary()["chats"], json!([{ "id": 1, "title": "New chat", "actions": 0 }]));
    }

    #[test]
    fn an_unused_chat_is_reused_instead_of_adding_another() {
        let mut chats = Chats::default();
        assert_eq!(chats.create(), 1);
        assert_eq!(chats.create(), 1);
    }

    #[test]
    fn a_new_chat_goes_first_and_becomes_current() {
        let mut chats = Chats::default();
        chats.say(1, "user", "Open the orders list");
        assert_eq!(chats.create(), 2);
        assert_eq!(chats.active_id(), 2);
        assert_eq!(chats.summary()["chats"][0]["id"], 2);
        assert_eq!(chats.summary()["messages"], json!([]));
    }

    #[test]
    fn the_first_thing_said_names_the_chat() {
        let mut chats = Chats::default();
        chats.say(1, "user", "Set the keyword filter to terrarium and tell me which products remain");
        chats.say(1, "user", "and now the orders");
        assert_eq!(chats.summary()["chats"][0]["title"], "Set the keyword filter to terrarium and tell me...");
    }

    #[test]
    fn selecting_a_chat_that_is_not_there_is_refused() {
        let mut chats = Chats::default();
        assert!(chats.select(9).is_err());
        assert_eq!(chats.active_id(), 1);
    }

    #[test]
    fn saved_chats_are_read_back() {
        let root = scratch("saved");
        let mut chats = Chats::default();
        chats.say(1, "user", "hello");
        chats.create();
        chats.save(&root).unwrap();
        let loaded = Chats::load(&root);
        assert_eq!(loaded.summary(), chats.summary());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_unreadable_file_is_kept_aside() {
        let root = scratch("broken");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("chats.json"), "not json").unwrap();
        let chats = Chats::load(&root);
        assert_eq!(chats.active_id(), 1);
        assert_eq!(std::fs::read_to_string(root.join("chats.unreadable.json")).unwrap(), "not json");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_file_that_is_not_utf8_is_also_kept_aside() {
        let root = scratch("not-utf8");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("chats.json"), [0xff, 0xfe, 0x00]).unwrap();
        let chats = Chats::load(&root);
        assert_eq!(chats.active_id(), 1);
        assert!(!root.join("chats.json").exists());
        assert_eq!(std::fs::read(root.join("chats.unreadable.json")).unwrap(), vec![0xff, 0xfe, 0x00]);
        let _ = std::fs::remove_dir_all(&root);
    }

    fn run_lines(run: &str) -> Vec<Value> {
        match run {
            "a" => vec![json!({ "seq": 1 }), json!({ "seq": 2 }), json!({ "seq": 3, "reverts": 2 }), json!({ "seq": 4, "reverts": 3 })],
            _ => vec![json!({ "seq": 2 })],
        }
    }

    #[test]
    fn a_chat_gets_its_own_actions_and_every_revert_of_them() {
        let lines = lines_of(&[ActionRef { run: "a".into(), seq: 2 }], run_lines);
        assert_eq!(lines.iter().map(|l| l["seq"].as_u64().unwrap()).collect::<Vec<_>>(), [2, 3, 4]);
        assert_eq!(lines[0]["run"], "a");
    }

    #[test]
    fn the_same_number_in_another_run_is_another_action() {
        let lines = lines_of(&[ActionRef { run: "b".into(), seq: 2 }], run_lines);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0]["run"], "b");
        assert!(lines_of(&[], run_lines).is_empty());
    }
}

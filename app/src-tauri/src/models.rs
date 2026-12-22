//! The models the chat can run on, and which one is active.

use std::path::PathBuf;

use serde_json::{json, Value};

use super::llama;

pub struct CatalogEntry {
    pub id: &'static str,
    pub name: &'static str,
    pub file: &'static str,
    pub url: &'static str,
    pub bytes: u64,
    pub licence: &'static str,
    pub note: &'static str,
    pub tests: &'static str,
}

pub const DEFAULT: &str = "qwen2.5-7b-instruct";

pub const CATALOG: &[CatalogEntry] = &[
    CatalogEntry {
        id: DEFAULT,
        name: "Qwen2.5 7B Instruct",
        file: "model.gguf",
        url: llama::DEFAULT_MODEL_URL,
        bytes: 4_683_074_240,
        licence: "Apache 2.0",
        note: "The default. It passes the three task turns. In its latest run it picked the wrong action to put back.",
        tests: "passed-task-turns",
    },
    CatalogEntry {
        id: "qwen3.5-4b",
        name: "Qwen3.5 4B",
        file: "qwen3.5-4b.gguf",
        url: "https://huggingface.co/unsloth/Qwen3.5-4B-GGUF/resolve/main/Qwen3.5-4B-Q4_K_M.gguf",
        bytes: 2_740_937_888,
        licence: "Apache 2.0",
        note: "Passed all four chat tests. Less than half the size of the default.",
        tests: "passed",
    },
    CatalogEntry {
        id: "qwen3-4b-instruct",
        name: "Qwen3 4B Instruct (2507)",
        file: "qwen3-4b-instruct.gguf",
        url: "https://huggingface.co/unsloth/Qwen3-4B-Instruct-2507-GGUF/resolve/main/Qwen3-4B-Instruct-2507-Q4_K_M.gguf",
        bytes: 2_497_281_120,
        licence: "Apache 2.0",
        note: "Failed two of four chat tests: it answered without moving to the other page, and could not find the action to put back.",
        tests: "failed",
    },
    CatalogEntry {
        id: "ministral-3-3b-instruct",
        name: "Ministral 3 3B Instruct",
        file: "ministral-3-3b-instruct.gguf",
        url: "https://huggingface.co/unsloth/Ministral-3-3B-Instruct-2512-GGUF/resolve/main/Ministral-3-3B-Instruct-2512-Q4_K_M.gguf",
        bytes: 2_146_497_824,
        licence: "Apache 2.0",
        note: "Passed all four chat tests. The smallest model here. Its maker says to keep the tool list short and the temperature low.",
        tests: "passed",
    },
    CatalogEntry {
        id: "gemma-4-e2b-it",
        name: "Gemma 4 E2B",
        file: "gemma-4-e2b-it.gguf",
        url: "https://huggingface.co/unsloth/gemma-4-E2B-it-GGUF/resolve/main/gemma-4-E2B-it-Q4_K_M.gguf",
        bytes: 3_106_738_272,
        licence: "Gemma Terms of Use",
        note: "Failed one of four chat tests: it could not find the action to put back. Its licence adds use restrictions the Apache models do not have.",
        tests: "failed",
    },
    CatalogEntry {
        id: "qwen3.5-9b",
        name: "Qwen3.5 9B",
        file: "qwen3.5-9b.gguf",
        url: "https://huggingface.co/unsloth/Qwen3.5-9B-GGUF/resolve/main/Qwen3.5-9B-Q4_K_M.gguf",
        bytes: 5_680_522_464,
        licence: "Apache 2.0",
        note: "Passed all four chat tests. The slowest model here.",
        tests: "passed",
    },
];

pub fn entry(id: &str) -> Option<&'static CatalogEntry> {
    CATALOG.iter().find(|e| e.id == id)
}

pub struct Store {
    root: PathBuf,
}

impl Store {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn settings_path(&self) -> PathBuf {
        self.root.join("settings.json")
    }

    pub fn model_path(&self, file: &str) -> PathBuf {
        self.root.join("models").join(file)
    }

    pub fn model_size(&self, file: &str) -> u64 {
        std::fs::metadata(self.model_path(file)).map(|m| m.len()).unwrap_or(0)
    }

    /// A file counts as present at 95% of its published size, so a download that
    /// stopped near the end is reported as missing rather than served.
    pub fn is_present(&self, entry: &CatalogEntry) -> bool {
        self.model_size(entry.file) >= entry.bytes / 20 * 19
    }

    /// The saved choice, or the default. A saved id that is no longer in the
    /// catalog falls back to the default rather than failing on every call.
    pub fn active_id(&self) -> String {
        let saved = std::fs::read_to_string(self.settings_path())
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .and_then(|v| v.get("model").and_then(Value::as_str).map(str::to_string));
        match saved {
            Some(id) if entry(&id).is_some() => id,
            _ => DEFAULT.to_string(),
        }
    }

    pub fn set_active(&self, id: &str) -> Result<(), String> {
        if entry(id).is_none() {
            return Err(format!("unknown model {id}"));
        }
        std::fs::create_dir_all(&self.root).map_err(|e| e.to_string())?;
        std::fs::write(self.settings_path(), json!({ "model": id }).to_string()).map_err(|e| e.to_string())
    }

    pub fn describe(&self, entry: &CatalogEntry) -> Value {
        let size = self.model_size(entry.file);
        json!({
            "id": entry.id,
            "name": entry.name,
            "file": entry.file,
            "url": entry.url,
            "bytes": entry.bytes,
            "sizeBytes": size,
            "licence": entry.licence,
            "note": entry.note,
            "tests": entry.tests,
            "present": self.is_present(entry),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{Store, CATALOG, DEFAULT};

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("bcm-models-{name}"));
            let _ = std::fs::remove_dir_all(&dir);
            Self(dir)
        }

        fn write(&self, file: &str, bytes: usize) {
            let path = self.0.join("models").join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, vec![0u8; bytes]).unwrap();
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn entry(id: &str) -> &'static super::CatalogEntry {
        CATALOG.iter().find(|e| e.id == id).unwrap()
    }

    #[test]
    fn every_entry_has_a_unique_id_and_file() {
        for (i, a) in CATALOG.iter().enumerate() {
            for b in &CATALOG[i + 1..] {
                assert_ne!(a.id, b.id, "duplicate id {}", a.id);
                assert_ne!(a.file, b.file, "duplicate file {}", a.file);
            }
        }
    }

    #[test]
    fn the_default_is_selected_when_nothing_is_saved() {
        let scratch = Scratch::new("nothing-saved");
        assert_eq!(Store::new(&scratch.0).active_id(), DEFAULT);
    }

    #[test]
    fn a_saved_choice_is_read_back() {
        let scratch = Scratch::new("saved-choice");
        let store = Store::new(&scratch.0);
        store.set_active("qwen3.5-4b").unwrap();
        assert_eq!(store.active_id(), "qwen3.5-4b");
    }

    #[test]
    fn an_unknown_model_is_refused_and_not_saved() {
        let scratch = Scratch::new("unknown-model");
        let store = Store::new(&scratch.0);
        assert!(store.set_active("no-such-model").is_err());
        assert_eq!(store.active_id(), DEFAULT);
    }

    #[test]
    fn a_missing_file_is_not_present() {
        let scratch = Scratch::new("missing-file");
        assert!(!Store::new(&scratch.0).is_present(entry("qwen3.5-4b")));
    }

    #[test]
    fn a_file_at_95_percent_of_its_size_is_present() {
        let scratch = Scratch::new("complete-file");
        let entry = entry("qwen3.5-4b");
        scratch.write(entry.file, (entry.bytes / 20 * 19) as usize);
        assert!(Store::new(&scratch.0).is_present(entry));
    }

    #[test]
    fn a_truncated_download_is_not_present() {
        let scratch = Scratch::new("truncated-file");
        let entry = entry("qwen3.5-4b");
        scratch.write(entry.file, (entry.bytes / 2) as usize);
        assert!(!Store::new(&scratch.0).is_present(entry));
    }
}

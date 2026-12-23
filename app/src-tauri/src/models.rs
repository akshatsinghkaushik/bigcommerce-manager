//! The models the chat can run on, and which one is active.

use std::path::PathBuf;

use serde_json::{json, Value};

use super::llama;
use super::ollama;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Provider {
    LlamaCpp,
    OllamaLocal,
    OllamaCloud,
}

impl Provider {
    pub fn id(self) -> &'static str {
        match self {
            Provider::LlamaCpp => "llama.cpp",
            Provider::OllamaLocal => "ollama-local",
            Provider::OllamaCloud => "ollama-cloud",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Provider::LlamaCpp => "llama.cpp on this computer",
            Provider::OllamaLocal => "Ollama on this computer",
            Provider::OllamaCloud => "Ollama Cloud",
        }
    }
}

pub const OLLAMA_LOCAL_PREFIX: &str = "ollama-local:";
pub const OLLAMA_CLOUD_PREFIX: &str = "ollama-cloud:";

/// An Ollama id is its model name behind the provider prefix, because one model
/// can exist both locally and in the cloud.
pub fn ollama_target(id: &str) -> Option<(&str, Provider)> {
    if let Some(name) = id.strip_prefix(OLLAMA_LOCAL_PREFIX) {
        return (!name.is_empty()).then_some((name, Provider::OllamaLocal));
    }
    id.strip_prefix(OLLAMA_CLOUD_PREFIX).filter(|name| !name.is_empty()).map(|name| (name, Provider::OllamaCloud))
}

pub fn is_valid_id(id: &str) -> bool {
    entry(id).is_some() || ollama_target(id).is_some()
}

/// Where a chat turn is sent. llama.cpp serves whatever file it was started
/// with under the name `local`; Ollama needs the real model name, and its cloud
/// endpoint needs the API key.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatTarget {
    pub provider: Provider,
    pub url: String,
    pub model: String,
    pub api_key: Option<String>,
}

impl ChatTarget {
    pub fn llama() -> Self {
        Self {
            provider: Provider::LlamaCpp,
            url: llama::endpoint("/v1/chat/completions"),
            model: "local".to_string(),
            api_key: None,
        }
    }

    pub fn from_id(id: &str, store: &Store) -> Self {
        match ollama_target(id) {
            Some((name, Provider::OllamaLocal)) => Self {
                provider: Provider::OllamaLocal,
                url: ollama::local_chat_url(),
                model: name.to_string(),
                api_key: None,
            },
            Some((name, Provider::OllamaCloud)) => Self {
                provider: Provider::OllamaCloud,
                url: ollama::cloud_chat_url(),
                model: name.to_string(),
                api_key: store.cloud_key(),
            },
            _ => Self::llama(),
        }
    }

    pub fn active(store: &Store) -> Self {
        Self::from_id(&store.active_id(), store)
    }

    pub fn is_ollama(&self) -> bool {
        self.provider != Provider::LlamaCpp
    }
}

pub struct CatalogEntry {
    pub id: &'static str,
    pub name: &'static str,
    pub file: &'static str,
    pub url: &'static str,
    pub bytes: u64,
    pub licence: &'static str,
    pub note: &'static str,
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
        note: "The default.",
    },
    CatalogEntry {
        id: "qwen3.5-4b",
        name: "Qwen3.5 4B",
        file: "qwen3.5-4b.gguf",
        url: "https://huggingface.co/unsloth/Qwen3.5-4B-GGUF/resolve/main/Qwen3.5-4B-Q4_K_M.gguf",
        bytes: 2_740_937_888,
        licence: "Apache 2.0",
        note: "Small and quick, from the Qwen 3.5 family.",
    },
    CatalogEntry {
        id: "qwen3-4b-instruct",
        name: "Qwen3 4B Instruct (2507)",
        file: "qwen3-4b-instruct.gguf",
        url: "https://huggingface.co/unsloth/Qwen3-4B-Instruct-2507-GGUF/resolve/main/Qwen3-4B-Instruct-2507-Q4_K_M.gguf",
        bytes: 2_497_281_120,
        licence: "Apache 2.0",
        note: "Small and quick, from the Qwen 3 family.",
    },
    CatalogEntry {
        id: "ministral-3-3b-instruct",
        name: "Ministral 3 3B Instruct",
        file: "ministral-3-3b-instruct.gguf",
        url: "https://huggingface.co/unsloth/Ministral-3-3B-Instruct-2512-GGUF/resolve/main/Ministral-3-3B-Instruct-2512-Q4_K_M.gguf",
        bytes: 2_146_497_824,
        licence: "Apache 2.0",
        note: "Mistral's small model.",
    },
    CatalogEntry {
        id: "granite-4.1-3b",
        name: "Granite 4.1 3B",
        file: "granite-4.1-3b.gguf",
        url: "https://huggingface.co/ibm-granite/granite-4.1-3b-GGUF/resolve/main/granite-4.1-3b-Q4_K_M.gguf",
        bytes: 2_099_501_664,
        licence: "Apache 2.0",
        note: "IBM's small model. The smallest download.",
    },
    CatalogEntry {
        id: "gemma-4-e2b-it",
        name: "Gemma 4 E2B",
        file: "gemma-4-e2b-it.gguf",
        url: "https://huggingface.co/unsloth/gemma-4-E2B-it-GGUF/resolve/main/gemma-4-E2B-it-Q4_K_M.gguf",
        bytes: 3_106_738_272,
        licence: "Gemma Terms of Use",
        note: "Google's small model. Its licence adds use restrictions the Apache models do not have.",
    },
    CatalogEntry {
        id: "qwen3.5-9b",
        name: "Qwen3.5 9B",
        file: "qwen3.5-9b.gguf",
        url: "https://huggingface.co/unsloth/Qwen3.5-9B-GGUF/resolve/main/Qwen3.5-9B-Q4_K_M.gguf",
        bytes: 5_680_522_464,
        licence: "Apache 2.0",
        note: "The largest download. Needs more memory than the others.",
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

    fn settings(&self) -> Value {
        std::fs::read_to_string(self.settings_path())
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .filter(Value::is_object)
            .unwrap_or_else(|| json!({}))
    }

    fn save_settings(&self, settings: &Value) -> Result<(), String> {
        std::fs::create_dir_all(&self.root).map_err(|e| e.to_string())?;
        let path = self.settings_path();
        let data = settings.to_string();
        #[cfg(unix)]
        {
            use std::io::Write as _;
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            // The file can hold the Ollama Cloud API key, so restrict it before
            // any key data is written rather than after.
            if path.exists() {
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
            }
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .mode(0o600)
                .open(&path)
                .map_err(|e| e.to_string())?;
            file.set_permissions(std::fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
            file.write_all(data.as_bytes()).map_err(|e| e.to_string())?;
        }
        #[cfg(not(unix))]
        {
            std::fs::write(&path, data).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// The saved choice, or the default. A saved id that is no longer in the
    /// catalog falls back to the default rather than failing on every call.
    pub fn active_id(&self) -> String {
        let saved = self.settings().get("model").and_then(Value::as_str).map(str::to_string);
        match saved {
            Some(id) if is_valid_id(&id) => id,
            _ => DEFAULT.to_string(),
        }
    }

    pub fn set_active(&self, id: &str) -> Result<(), String> {
        if !is_valid_id(id) {
            return Err(format!("unknown model {id}"));
        }
        let mut settings = self.settings();
        settings["model"] = json!(id);
        self.save_settings(&settings)
    }

    /// Ollama Cloud key: the environment wins, so a CI or shell session can
    /// keep it out of the settings file.
    pub fn cloud_key(&self) -> Option<String> {
        std::env::var("OLLAMA_API_KEY")
            .ok()
            .filter(|key| !key.trim().is_empty())
            .or_else(|| self.stored_cloud_key())
    }

    pub fn stored_cloud_key(&self) -> Option<String> {
        self.settings()
            .get("ollamaKey")
            .and_then(Value::as_str)
            .map(|key| key.trim().to_string())
            .filter(|key| !key.is_empty())
    }

    pub fn set_cloud_key(&self, key: Option<&str>) -> Result<(), String> {
        let mut settings = self.settings();
        match key.map(str::trim).filter(|key| !key.is_empty()) {
            Some(key) => settings["ollamaKey"] = json!(key),
            None => {
                if let Some(map) = settings.as_object_mut() {
                    map.remove("ollamaKey");
                }
            }
        }
        self.save_settings(&settings)
    }

    pub fn describe(&self, entry: &CatalogEntry) -> Value {
        let size = self.model_size(entry.file);
        json!({
            "id": entry.id,
            "name": entry.name,
            "provider": Provider::LlamaCpp.id(),
            "providerLabel": Provider::LlamaCpp.label(),
            "tools": true,
            "file": entry.file,
            "url": entry.url,
            "bytes": entry.bytes,
            "sizeBytes": size,
            "licence": entry.licence,
            "note": entry.note,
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

    /// A tiny catalog entry, so threshold tests do not write gigabytes of zeros.
    fn tiny_entry() -> super::CatalogEntry {
        super::CatalogEntry { id: "tiny", name: "Tiny", file: "tiny.gguf", url: "https://example.test/tiny.gguf", bytes: 1000, licence: "test", note: "test" }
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
        assert!(!Store::new(&scratch.0).is_present(&tiny_entry()));
    }

    #[test]
    fn a_file_at_95_percent_of_its_size_is_present() {
        let scratch = Scratch::new("complete-file");
        let entry = tiny_entry();
        scratch.write(entry.file, (entry.bytes / 20 * 19) as usize);
        assert!(Store::new(&scratch.0).is_present(&entry));
    }

    #[test]
    fn ollama_ids_round_trip_with_the_provider_prefix() {
        assert_eq!(super::ollama_target("ollama-local:qwen3:4b"), Some(("qwen3:4b", super::Provider::OllamaLocal)));
        assert_eq!(super::ollama_target("ollama-cloud:deepseek-v4.1-flash:1214"), Some(("deepseek-v4.1-flash:1214", super::Provider::OllamaCloud)));
        assert_eq!(super::ollama_target("ollama-local:"), None);
        assert_eq!(super::ollama_target("qwen3.5-4b"), None);
    }

    #[test]
    fn an_ollama_model_can_be_saved_and_kept() {
        let scratch = Scratch::new("ollama-choice");
        let store = Store::new(&scratch.0);
        store.set_active("ollama-local:qwen3:4b").unwrap();
        assert_eq!(store.active_id(), "ollama-local:qwen3:4b");
        store.set_active("ollama-cloud:deepseek-v4.1-flash:1214").unwrap();
        assert_eq!(store.active_id(), "ollama-cloud:deepseek-v4.1-flash:1214");
    }

    #[test]
    fn the_cloud_key_survives_a_model_change_and_can_be_cleared() {
        let scratch = Scratch::new("cloud-key");
        let store = Store::new(&scratch.0);
        store.set_cloud_key(Some("  secret-key  ")).unwrap();
        assert_eq!(store.stored_cloud_key().as_deref(), Some("secret-key"));
        store.set_active("ollama-cloud:deepseek-v4.1-flash:1214").unwrap();
        assert_eq!(store.stored_cloud_key().as_deref(), Some("secret-key"));
        assert_eq!(store.active_id(), "ollama-cloud:deepseek-v4.1-flash:1214");
        store.set_cloud_key(Some("   ")).unwrap();
        assert_eq!(store.stored_cloud_key(), None);
        store.set_cloud_key(Some("again")).unwrap();
        store.set_cloud_key(None).unwrap();
        assert_eq!(store.stored_cloud_key(), None);
        assert_eq!(store.active_id(), "ollama-cloud:deepseek-v4.1-flash:1214");
    }

    #[test]
    fn a_chat_target_follows_the_provider() {
        let scratch = Scratch::new("chat-target");
        let store = Store::new(&scratch.0);
        store.set_active("qwen3.5-4b").unwrap();
        let llama = super::ChatTarget::active(&store);
        assert_eq!((llama.provider, llama.model.as_str()), (super::Provider::LlamaCpp, "local"));
        assert!(llama.url.ends_with("/v1/chat/completions"));

        store.set_active("ollama-local:qwen3:4b").unwrap();
        let local = super::ChatTarget::active(&store);
        assert_eq!((local.provider, local.model.as_str()), (super::Provider::OllamaLocal, "qwen3:4b"));
        assert!(local.url.ends_with("/v1/chat/completions"));
        assert!(local.api_key.is_none());

        store.set_active("ollama-cloud:deepseek-v4.1-flash:1214").unwrap();
        store.set_cloud_key(Some("stored-key")).unwrap();
        let cloud = super::ChatTarget::active(&store);
        assert_eq!((cloud.provider, cloud.model.as_str()), (super::Provider::OllamaCloud, "deepseek-v4.1-flash:1214"));
        assert!(cloud.url.ends_with("/chat/completions"));
        // An environment key would win, so only check when it is unset.
        if std::env::var_os("OLLAMA_API_KEY").is_none() {
            assert_eq!(cloud.api_key.as_deref(), Some("stored-key"));
        }
    }

    #[test]
    fn a_truncated_download_is_not_present() {
        let scratch = Scratch::new("truncated-file");
        let entry = tiny_entry();
        scratch.write(entry.file, (entry.bytes / 2) as usize);
        assert!(!Store::new(&scratch.0).is_present(&entry));
    }

    #[cfg(unix)]
    #[test]
    fn settings_are_owner_only_from_the_first_save() {
        use std::os::unix::fs::PermissionsExt;
        let scratch = Scratch::new("settings-mode");
        let store = Store::new(&scratch.0);
        store.set_cloud_key(Some("secret-key")).unwrap();
        let mode = std::fs::metadata(store.settings_path()).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
}

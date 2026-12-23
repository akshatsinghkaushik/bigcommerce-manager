use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::error::{AppError, Result};

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct FileConfig {
    #[serde(rename = "storeUrl", default, skip_serializing_if = "Option::is_none")]
    pub store_url: Option<String>,
    #[serde(rename = "profile", default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    #[serde(rename = "headless", default, skip_serializing_if = "Option::is_none")]
    pub headless: Option<bool>,
    #[serde(rename = "keepFrames", default, skip_serializing_if = "Option::is_none")]
    pub keep_frames: Option<bool>,
}

pub struct Config {
    pub store_url: String,
    pub profile: PathBuf,
    pub headless: bool,
    pub no_record: bool,
    pub keep_frames: bool,
    pub session_max_age_ms: u64,
    pub path: PathBuf,
}

impl Config {
    pub fn to_json(&self) -> Value {
        json!({
            "storeUrl": self.store_url,
            "profile": self.profile.to_string_lossy(),
            "headless": self.headless,
            "record": !self.no_record,
            "keepFrames": self.keep_frames,
            "configPath": self.path.to_string_lossy(),
        })
    }
}

pub fn home() -> PathBuf {
    PathBuf::from(
        std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .unwrap_or_else(|_| ".".to_string()),
    )
}

pub fn path() -> PathBuf {
    home().join(".config/bigcommerce-manager/config.json")
}

pub fn default_profile() -> PathBuf {
    home().join(".local/share/bigcommerce-manager/profile")
}

/// Read the config file. A missing file is an empty config; an unreadable or
/// malformed file is an error naming the path, never silently replaced.
fn read_file(file_path: &std::path::Path) -> Result<FileConfig> {
    match std::fs::read_to_string(file_path) {
        Ok(raw) => serde_json::from_str(&raw).map_err(|err| {
            AppError::new(
                "bad_config",
                format!("{} is not valid JSON: {err}. Fix or remove the file.", file_path.display()),
            )
        }),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(FileConfig::default()),
        Err(err) => Err(AppError::new(
            "config_unreadable",
            format!("could not read {}: {err}", file_path.display()),
        )),
    }
}

pub fn load() -> Result<Config> {
    let file_path = path();
    let file = read_file(&file_path)?;
    let env = |k: &str| std::env::var(k).ok();
    let profile = env("BC_PROFILE")
        .or(file.profile)
        .map(PathBuf::from)
        .unwrap_or_else(default_profile);
    Ok(Config {
        store_url: env("BC_STORE_URL")
            .or(file.store_url)
            .unwrap_or_default()
            .trim_end_matches('/')
            .to_string(),
        profile,
        headless: env("BC_HEADLESS").map(|v| v != "0").unwrap_or(file.headless.unwrap_or(true)),
        no_record: env("BC_RECORD").map(|v| v == "0").unwrap_or(false),
        keep_frames: env("BC_KEEP_FRAMES").map(|v| v == "1").unwrap_or(file.keep_frames.unwrap_or(false)),
        session_max_age_ms: env("BC_SESSION_MAX_AGE_MS")
            .and_then(|v| v.parse().ok())
            .unwrap_or(6 * 60 * 60 * 1000),
        path: file_path,
    })
}

pub fn save_store(url: &str) -> Result<()> {
    update(|f| f.store_url = Some(url.trim_end_matches('/').to_string()))
}

pub fn save_profile(profile: &str) -> Result<()> {
    update(|f| f.profile = Some(profile.to_string()))
}

fn update(change: impl FnOnce(&mut FileConfig)) -> Result<()> {
    let file_path = path();
    if let Some(dir) = file_path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut file = read_file(&file_path)?;
    change(&mut file);
    std::fs::write(&file_path, serde_json::to_string_pretty(&file).unwrap_or_default())?;
    Ok(())
}

/// Runs live under the data folder, unless `BC_SESSIONS_ROOT` points elsewhere,
/// which the unit tests use to keep their runs out of a person's list.
pub fn sessions_root() -> PathBuf {
    std::env::var_os("BC_SESSIONS_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".local/share/bigcommerce-manager/sessions"))
}

pub fn no_store_error() -> AppError {
    AppError::new(
        "no_store",
        "No store configured. Run with --store https://store-abc.mybigcommerce.com, set BC_STORE_URL, or call bc_config.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_is_empty_but_a_broken_one_names_its_path() {
        let dir = std::env::temp_dir().join(format!("bcm-config-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let missing = dir.join("missing.json");
        let _ = std::fs::remove_file(&missing);
        let empty = read_file(&missing).expect("a missing config is an empty config");
        assert!(empty.store_url.is_none());

        let broken = dir.join("broken.json");
        std::fs::write(&broken, "{ \"storeUrl\": \"https://x.test\", }").unwrap();
        let err = read_file(&broken).expect_err("malformed JSON must be reported");
        assert_eq!(err.code, "bad_config");
        assert!(err.message.contains("broken.json"), "{}", err.message);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_saved_store_keeps_the_other_settings() {
        let dir = std::env::temp_dir().join(format!("bcm-config-keep-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("config.json");
        std::fs::write(&file, r#"{ "storeUrl": "https://a.test", "profile": "/tmp/p", "headless": false }"#).unwrap();
        let mut parsed = read_file(&file).unwrap();
        parsed.store_url = Some("https://b.test".into());
        std::fs::write(&file, serde_json::to_string_pretty(&parsed).unwrap()).unwrap();
        let again = read_file(&file).unwrap();
        assert_eq!(again.store_url.as_deref(), Some("https://b.test"));
        assert_eq!(again.profile.as_deref(), Some("/tmp/p"));
        assert_eq!(again.headless, Some(false));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

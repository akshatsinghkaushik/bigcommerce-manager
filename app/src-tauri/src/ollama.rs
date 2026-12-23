//! The two Ollama endpoints: the Ollama app on this computer, and Ollama Cloud.
//! Both speak the OpenAI-compatible API, so the chat agent sends the same body
//! to either; only the address, the model name and the cloud key differ.

use std::time::Duration;

use serde_json::{json, Value};

use super::models::Store;

const TIMEOUT: Duration = Duration::from_secs(8);

pub fn normalize_host(raw: &str) -> String {
    let host = raw.trim().trim_end_matches('/');
    if host.starts_with("http://") || host.starts_with("https://") {
        host.to_string()
    } else {
        format!("http://{host}")
    }
}

/// `OLLAMA_HOST` is what the Ollama client uses, so the app follows it.
pub fn local_base() -> String {
    match std::env::var("OLLAMA_HOST") {
        Ok(host) if !host.trim().is_empty() => normalize_host(&host),
        _ => "http://127.0.0.1:11434".to_string(),
    }
}

pub fn local_chat_url() -> String {
    format!("{}/v1/chat/completions", local_base())
}

/// `OLLAMA_CLOUD_URL` may name the host or the versioned base.
pub fn cloud_base() -> String {
    let raw = std::env::var("OLLAMA_CLOUD_URL").ok().filter(|v| !v.trim().is_empty());
    let base = normalize_host(raw.as_deref().unwrap_or("https://ollama.com"));
    if base.ends_with("/v1") { base } else { format!("{base}/v1") }
}

pub fn cloud_chat_url() -> String {
    format!("{}/chat/completions", cloud_base())
}

pub fn cloud_models_url() -> String {
    format!("{}/models", cloud_base())
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder().timeout(TIMEOUT).build().map_err(|e| e.to_string())
}

/// The models the local Ollama serves, from `/api/tags`. A model that reports
/// capabilities without `tools` cannot run the chat agent; it is still listed
/// so the window can say why it is not selectable.
pub fn parse_local_models(body: &Value) -> Vec<Value> {
    let list = body.get("models").and_then(Value::as_array).cloned().unwrap_or_default();
    list.into_iter()
        .filter_map(|m| {
            let id = m.get("name").or_else(|| m.get("model")).and_then(Value::as_str)?.to_string();
            let capabilities: Vec<String> = m
                .get("capabilities")
                .and_then(Value::as_array)
                .map(|c| c.iter().filter_map(Value::as_str).map(str::to_string).collect())
                .unwrap_or_default();
            // Ollama before capabilities existed only listed chat models.
            let chat = capabilities.is_empty()
                || capabilities.iter().any(|c| c == "completion" || c == "tools");
            if !chat {
                return None;
            }
            let tools = capabilities.is_empty() || capabilities.iter().any(|c| c == "tools");
            Some(json!({
                "id": id,
                "name": id,
                "bytes": m.get("size").and_then(Value::as_u64).unwrap_or(0),
                "parameterSize": m.pointer("/details/parameter_size").and_then(Value::as_str).unwrap_or(""),
                "quantization": m.pointer("/details/quantization_level").and_then(Value::as_str).unwrap_or(""),
                "capabilities": capabilities,
                "tools": tools,
            }))
        })
        .collect()
}

/// The cloud catalogue, from `GET https://ollama.com/v1/models`.
pub fn parse_cloud_models(body: &Value) -> Vec<Value> {
    let list = body.get("data").and_then(Value::as_array).cloned().unwrap_or_default();
    list.into_iter()
        .filter_map(|m| {
            let id = m.get("id").and_then(Value::as_str)?.to_string();
            Some(json!({ "id": id, "name": id, "tools": true }))
        })
        .collect()
}

pub async fn local_models() -> Result<Vec<Value>, String> {
    let url = format!("{}/api/tags", local_base());
    let body: Value = client()?
        .get(&url)
        .send()
        .await
        .map_err(|_| format!("Ollama is not answering at {}", local_base()))?
        .error_for_status()
        .map_err(|e| format!("Ollama at {} answered {e}", local_base()))?
        .json()
        .await
        .map_err(|e| format!("Ollama at {} sent an unexpected reply: {e}", local_base()))?;
    Ok(parse_local_models(&body))
}

pub async fn cloud_models(key: &str) -> Result<Vec<Value>, String> {
    let response = client()?
        .get(cloud_models_url())
        .bearer_auth(key)
        .send()
        .await
        .map_err(|_| "Ollama Cloud did not answer".to_string())?;
    let status = response.status();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err("Ollama Cloud refused the API key".to_string());
    }
    if !status.is_success() {
        return Err(format!("Ollama Cloud answered {status}"));
    }
    let body: Value = response.json().await.map_err(|e| format!("Ollama Cloud sent an unexpected reply: {e}"))?;
    Ok(parse_cloud_models(&body))
}

/// Whether each Ollama endpoint is usable, and the models it offers.
pub async fn status(store: &Store) -> Value {
    let local = match local_models().await {
        Ok(models) => json!({ "reachable": true, "base": local_base(), "models": models, "error": null }),
        Err(error) => json!({ "reachable": false, "base": local_base(), "models": [], "error": error }),
    };
    let cloud = match store.cloud_key() {
        Some(key) => match cloud_models(&key).await {
            Ok(models) => json!({ "reachable": true, "base": cloud_base(), "keySet": true, "models": models, "error": null }),
            Err(error) => json!({ "reachable": false, "base": cloud_base(), "keySet": true, "models": [], "error": error }),
        },
        None => json!({
            "reachable": false,
            "base": cloud_base(),
            "keySet": false,
            "models": [],
            "error": "Add an Ollama Cloud API key",
        }),
    };
    json!({ "local": local, "cloud": cloud })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{normalize_host, parse_cloud_models, parse_local_models};

    #[test]
    fn a_host_without_a_scheme_keeps_its_port() {
        assert_eq!(normalize_host("127.0.0.1:11434"), "http://127.0.0.1:11434");
        assert_eq!(normalize_host(" http://box:11434/ "), "http://box:11434");
        assert_eq!(normalize_host("https://ollama.com"), "https://ollama.com");
    }

    #[test]
    fn local_models_keep_their_size_and_tool_support() {
        let body = json!({
            "models": [
                {
                    "name": "qwen3:4b",
                    "size": 2_600_000_000u64,
                    "details": { "parameter_size": "4.0B", "quantization_level": "Q4_K_M" },
                    "capabilities": ["completion", "tools", "thinking"]
                },
                {
                    "name": "qwen2.5vl:7b",
                    "size": 5_969_245_856u64,
                    "details": { "parameter_size": "8.3B", "quantization_level": "Q4_K_M" },
                    "capabilities": ["completion", "vision"]
                },
                { "name": "phonon:latest", "size": 112_861_759u64, "capabilities": ["speech"] }
            ]
        });
        let models = parse_local_models(&body);
        assert_eq!(models.len(), 2, "speech-only models are not chat models");
        assert_eq!(models[0]["id"], "qwen3:4b");
        assert_eq!(models[0]["bytes"], 2_600_000_000u64);
        assert_eq!(models[0]["parameterSize"], "4.0B");
        assert_eq!(models[0]["tools"], true);
        assert_eq!(models[1]["id"], "qwen2.5vl:7b");
        assert_eq!(models[1]["tools"], false);
    }

    #[test]
    fn cloud_models_are_the_ids_the_api_lists() {
        let body = json!({ "object": "list", "data": [
            { "id": "deepseek-v4.1-flash:1214", "object": "model" },
            { "id": "glm-5.4", "object": "model" }
        ]});
        let models = parse_cloud_models(&body);
        assert_eq!(models.iter().map(|m| m["id"].as_str().unwrap()).collect::<Vec<_>>(), vec!["deepseek-v4.1-flash:1214", "glm-5.4"]);
        assert_eq!(models[0]["tools"], true);
        assert!(parse_cloud_models(&json!({})).is_empty());
    }
}

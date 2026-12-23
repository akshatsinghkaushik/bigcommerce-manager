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

/// The Ollama client's default port when `OLLAMA_HOST` names only a host.
fn local_host(raw: &str) -> String {
    let base = normalize_host(raw);
    let (scheme, rest) = base.split_once("://").unwrap_or(("http", base.as_str()));
    let (authority, path) = match rest.split_once('/') {
        Some((authority, path)) => (authority, format!("/{path}")),
        None => (rest, String::new()),
    };
    let (host, port) = if let Some(inner) = authority.strip_prefix('[') {
        match inner.split_once(']') {
            Some((addr, tail)) => (
                format!("[{addr}]"),
                tail.strip_prefix(':').filter(|p| p.chars().all(|c| c.is_ascii_digit())).map(str::to_string),
            ),
            None => (authority.to_string(), None),
        }
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) => (h.to_string(), Some(p.to_string())),
            _ => (authority.to_string(), None),
        }
    };
    // A server bound to 0.0.0.0 cannot be reached as a client on some platforms.
    let host = if host == "0.0.0.0" { "127.0.0.1".to_string() } else { host };
    match port {
        Some(port) => format!("{scheme}://{host}:{port}{path}"),
        None => format!("{scheme}://{host}:11434{path}"),
    }
}

/// `OLLAMA_HOST` is what the Ollama client uses, so the app follows it.
pub fn local_base() -> String {
    match std::env::var("OLLAMA_HOST") {
        Ok(host) if !host.trim().is_empty() => local_host(&host),
        _ => "http://127.0.0.1:11434".to_string(),
    }
}

pub fn local_chat_url() -> String {
    format!("{}/v1/chat/completions", local_base())
}

fn is_loopback(rest: &str) -> bool {
    let authority = rest.split('/').next().unwrap_or("");
    let host = if let Some(inner) = authority.strip_prefix('[') {
        inner.split(']').next().unwrap_or("")
    } else {
        authority.rsplit_once(':').filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit())).map_or(authority, |(h, _)| h)
    };
    matches!(host, "localhost" | "127.0.0.1" | "::1")
}

/// Ollama Cloud always uses https. A bare host gets the scheme; an explicit
/// `http://` is refused unless it points at loopback.
fn cloud_host(raw: &str) -> Result<String, String> {
    let host = raw.trim().trim_end_matches('/');
    let (scheme, rest) = if let Some(rest) = host.strip_prefix("http://") {
        ("http", rest)
    } else if let Some(rest) = host.strip_prefix("https://") {
        ("https", rest)
    } else {
        ("https", host)
    };
    let rest = rest.trim_end_matches('/');
    if rest.is_empty() {
        return Err("OLLAMA_CLOUD_URL has no host".to_string());
    }
    if scheme == "http" && !is_loopback(rest) {
        return Err(format!("OLLAMA_CLOUD_URL must use https:// (got http://{rest})"));
    }
    Ok(format!("{scheme}://{rest}"))
}

/// The cloud address without its `/v1` suffix.
pub fn cloud_root() -> Result<String, String> {
    let raw = std::env::var("OLLAMA_CLOUD_URL").ok().filter(|v| !v.trim().is_empty());
    let mut base = cloud_host(raw.as_deref().unwrap_or("https://ollama.com"))?;
    if base.ends_with("/v1") {
        base.truncate(base.len() - 3);
    }
    Ok(base)
}

/// `OLLAMA_CLOUD_URL` may name the host or the versioned base.
pub fn cloud_base() -> String {
    cloud_root().map(|root| format!("{root}/v1")).unwrap_or_default()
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

/// The cloud catalogue, from `GET https://ollama.com/v1/models`. Model tool
/// support comes from the model's capabilities (reported by `/api/tags`), and
/// stays null when the endpoint does not report them.
pub fn parse_cloud_models(body: &Value, tags: Option<&Value>) -> Vec<Value> {
    let list = body.get("data").and_then(Value::as_array).cloned().unwrap_or_default();
    let capabilities_of = |id: &str| -> Option<Vec<String>> {
        let models = tags?.get("models")?.as_array()?;
        let found = models.iter().find(|m| {
            m.get("name").and_then(Value::as_str) == Some(id) || m.get("model").and_then(Value::as_str) == Some(id)
        })?;
        let caps = found.get("capabilities")?.as_array()?;
        Some(caps.iter().filter_map(Value::as_str).map(str::to_string).collect())
    };
    list.into_iter()
        .filter_map(|m| {
            let id = m.get("id").and_then(Value::as_str)?.to_string();
            let capabilities = m
                .get("capabilities")
                .and_then(Value::as_array)
                .map(|c| c.iter().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>())
                .or_else(|| capabilities_of(&id));
            let tools = capabilities.as_ref().map(|c| c.iter().any(|c| c == "tools"));
            Some(json!({
                "id": id,
                "name": id,
                "capabilities": capabilities.unwrap_or_default(),
                "tools": tools,
            }))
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
    let root = cloud_root()?;
    let http = client()?;
    let response = http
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
    // The cloud tags endpoint reports each model's capabilities; if it cannot
    // be read, the capabilities stay unknown instead of being assumed.
    let tags: Option<Value> = match http.get(format!("{root}/api/tags")).bearer_auth(key).send().await {
        Ok(reply) if reply.status().is_success() => reply.json().await.ok(),
        _ => None,
    };
    Ok(parse_cloud_models(&body, tags.as_ref()))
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

    use super::{cloud_host, local_host, normalize_host, parse_cloud_models, parse_local_models};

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
        let tags = json!({ "models": [
            { "name": "deepseek-v4.1-flash:1214", "capabilities": ["completion", "tools", "thinking"] },
            { "name": "glm-5.4", "capabilities": ["completion", "vision"] }
        ]});
        let models = parse_cloud_models(&body, Some(&tags));
        assert_eq!(models.iter().map(|m| m["id"].as_str().unwrap()).collect::<Vec<_>>(), vec!["deepseek-v4.1-flash:1214", "glm-5.4"]);
        assert_eq!(models[0]["tools"], true);
        assert_eq!(models[1]["tools"], false);
        // Without the tags endpoint the capability is unknown, not assumed.
        let unknown = parse_cloud_models(&body, None);
        assert!(unknown[0]["tools"].is_null());
        assert!(parse_cloud_models(&json!({}), None).is_empty());
    }

    #[test]
    fn a_local_host_without_a_port_gets_the_ollama_default() {
        assert_eq!(local_host("127.0.0.1"), "http://127.0.0.1:11434");
        assert_eq!(local_host("0.0.0.0"), "http://127.0.0.1:11434");
        assert_eq!(local_host("0.0.0.0:1234"), "http://127.0.0.1:1234");
        assert_eq!(local_host("box:9000"), "http://box:9000");
        assert_eq!(local_host("https://box"), "https://box:11434");
        assert_eq!(local_host("http://127.0.0.1:11434/"), "http://127.0.0.1:11434");
    }

    #[test]
    fn cloud_hosts_default_to_https_and_refuse_cleartext_elsewhere() {
        assert_eq!(cloud_host("ollama.com").as_deref(), Ok("https://ollama.com"));
        assert_eq!(cloud_host("https://ollama.com/v1/").as_deref(), Ok("https://ollama.com/v1"));
        assert_eq!(cloud_host("http://127.0.0.1:11434").as_deref(), Ok("http://127.0.0.1:11434"));
        assert_eq!(cloud_host("http://localhost:11434").as_deref(), Ok("http://localhost:11434"));
        assert!(cloud_host("http://ollama.com").is_err());
        assert!(cloud_host("").is_err());
    }
}

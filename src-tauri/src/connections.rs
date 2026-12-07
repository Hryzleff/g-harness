use std::process::Stdio;

use serde_json::Value;
use tokio::process::Command;
use url::Url;

use crate::error::AppError;
use crate::models::API_PROTOCOLS;

/// Loads model IDs from `/models` through the platform `curl` binary.
/// This keeps TLS out of the app build while still supporting real HTTPS endpoints.
pub async fn fetch_remote_models(
    base_url: &str,
    api_key: &str,
    protocol: &str,
) -> Result<Vec<String>, AppError> {
    if !API_PROTOCOLS.contains(&protocol) {
        return Err(AppError::Other(format!("Unknown protocol: {protocol}")));
    }
    let base = base_url.trim().trim_end_matches('/');
    if !(base.starts_with("https://") || base.starts_with("http://")) {
        return Err(AppError::Other(
            "Base URL must start with http:// or https://".into(),
        ));
    }
    let mut url = models_endpoint(base, protocol)?;
    let key = api_key.trim();
    let mut headers: Vec<String> = Vec::new();
    match protocol {
        "anthropic-messages" => {
            if !key.is_empty() {
                headers.push(format!("x-api-key: {key}"));
            }
            headers.push("anthropic-version: 2023-06-01".into());
        }
        "google-generative-ai" => {
            if !key.is_empty() {
                url.query_pairs_mut().append_pair("key", key);
            }
        }
        _ => {
            if !key.is_empty() {
                headers.push(format!("Authorization: Bearer {key}"));
            }
        }
    }

    let curl = crate::mcp_registry::find_in_path("curl")
        .ok_or_else(|| AppError::Other("curl is required to fetch remote model lists".into()))?;
    let mut command = Command::new(curl);
    command
        .arg("-sS")
        .arg("--max-time")
        .arg("20")
        .arg("-w")
        .arg("\n%{http_code}");
    for header in &headers {
        command.arg("-H").arg(header);
    }
    command
        .arg(url.as_str())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let output = command
        .output()
        .await
        .map_err(|error| AppError::Other(format!("Models request failed: {error}")))?;
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if !output.status.success() {
        return Err(AppError::Other(format!(
            "Models request failed: {}",
            if stderr.is_empty() {
                output.status.to_string()
            } else {
                stderr
            }
        )));
    }

    let (body, status) = stdout
        .rsplit_once('\n')
        .map(|(body, status)| (body.to_string(), status.trim().to_string()))
        .unwrap_or((stdout, String::new()));
    if status
        .parse::<u16>()
        .map(|code| code >= 400)
        .unwrap_or(false)
    {
        let detail: String = body.chars().take(300).collect();
        return Err(AppError::Other(format!(
            "Models endpoint returned {status}: {detail}"
        )));
    }
    let value: Value = serde_json::from_str(body.trim())
        .map_err(|_| AppError::Other("Models endpoint returned invalid JSON".into()))?;
    let mut ids = extract_ids(&value);
    ids.sort();
    ids.dedup();
    if ids.is_empty() {
        return Err(AppError::Other(
            "Models endpoint returned no model IDs".into(),
        ));
    }
    Ok(ids)
}

fn models_endpoint(base: &str, protocol: &str) -> Result<Url, AppError> {
    let url = if protocol == "google-generative-ai" {
        if base.ends_with("/v1beta") {
            format!("{base}/models")
        } else {
            format!("{base}/v1beta/models")
        }
    } else if base.ends_with("/v1") {
        format!("{base}/models")
    } else {
        format!("{base}/v1/models")
    };
    Url::parse(&url).map_err(|error| AppError::Other(format!("Invalid Base URL: {error}")))
}

fn extract_ids(value: &Value) -> Vec<String> {
    if let Some(items) = value.get("data").and_then(Value::as_array) {
        return items.iter().filter_map(item_id).collect();
    }
    if let Some(items) = value.get("models").and_then(Value::as_array) {
        return items.iter().filter_map(item_id).collect();
    }
    if let Some(items) = value.as_array() {
        return items.iter().filter_map(item_id).collect();
    }
    Vec::new()
}

fn item_id(item: &Value) -> Option<String> {
    if let Some(id) = item.as_str() {
        return Some(id.trim().to_string()).filter(|id| !id.is_empty());
    }
    let raw = item
        .get("id")
        .and_then(Value::as_str)
        .or_else(|| item.get("name").and_then(Value::as_str))?;
    Some(
        raw.trim()
            .strip_prefix("models/")
            .unwrap_or(raw.trim())
            .to_string(),
    )
    .filter(|id| !id.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_openai_and_google_shapes() {
        assert_eq!(
            extract_ids(&serde_json::json!({ "data": [{ "id": "gpt-4.1" }] })),
            vec!["gpt-4.1"]
        );
        assert_eq!(
            extract_ids(&serde_json::json!({ "models": [{ "name": "models/gemini-2.5-pro" }] })),
            vec!["gemini-2.5-pro"]
        );
    }

    #[test]
    fn builds_models_endpoint_from_base() {
        assert_eq!(
            models_endpoint("https://api.openai.com/v1", "openai-responses")
                .unwrap()
                .as_str(),
            "https://api.openai.com/v1/models"
        );
        assert_eq!(
            models_endpoint(
                "https://generativelanguage.googleapis.com/v1beta",
                "google-generative-ai"
            )
            .unwrap()
            .as_str(),
            "https://generativelanguage.googleapis.com/v1beta/models"
        );
    }

    #[test]
    fn fetches_models_from_openai_compatible_endpoint() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener");
        let port = listener.local_addr().expect("addr").port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut buffer = [0u8; 1024];
            let _ = stream.read(&mut buffer);
            let body = r#"{"data":[{"id":"model-a"},{"id":"model-b"}]}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        });
        let runtime = tokio::runtime::Runtime::new().expect("runtime");
        let ids = runtime
            .block_on(fetch_remote_models(
                &format!("http://127.0.0.1:{port}/v1"),
                "",
                "openai-completions",
            ))
            .expect("models");
        server.join().expect("server");
        assert_eq!(ids, vec!["model-a".to_string(), "model-b".to_string()]);
    }
}

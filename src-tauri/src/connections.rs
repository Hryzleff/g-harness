use std::process::Stdio;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::process::Command;
use url::Url;

use crate::error::AppError;
use crate::models::{ModelMetadata, ProxyConfig, API_PROTOCOLS};

/// One model from a provider catalog, with whatever metadata the endpoint
/// actually exposed. `metadata` may be empty; it is never fabricated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteModel {
    pub id: String,
    pub metadata: ModelMetadata,
}

/// Loads model IDs from `/models` through the platform `curl` binary.
/// This keeps TLS out of the app build while still supporting real HTTPS endpoints.
#[cfg(test)]
pub async fn fetch_remote_models(
    base_url: &str,
    api_key: &str,
    protocol: &str,
) -> Result<Vec<String>, AppError> {
    fetch_remote_models_with_proxy(base_url, api_key, protocol, None).await
}

pub async fn fetch_remote_models_with_proxy(
    base_url: &str,
    api_key: &str,
    protocol: &str,
    proxy: Option<&ProxyConfig>,
) -> Result<Vec<String>, AppError> {
    let catalog =
        fetch_model_catalog_with_proxy(base_url, api_key, protocol, "custom", proxy).await?;
    let mut ids: Vec<String> = catalog.into_iter().map(|model| model.id).collect();
    ids.sort();
    ids.dedup();
    Ok(ids)
}

/// Fetches the model list and whatever per-model metadata the endpoint exposes.
/// `provider` is the connection preset ID; it only selects the discovery shape.
pub async fn fetch_model_catalog(
    base_url: &str,
    api_key: &str,
    protocol: &str,
    provider: &str,
) -> Result<Vec<RemoteModel>, AppError> {
    fetch_model_catalog_with_proxy(base_url, api_key, protocol, provider, None).await
}

pub async fn fetch_model_catalog_with_proxy(
    base_url: &str,
    api_key: &str,
    protocol: &str,
    provider: &str,
    proxy: Option<&ProxyConfig>,
) -> Result<Vec<RemoteModel>, AppError> {
    if !API_PROTOCOLS.contains(&protocol) {
        return Err(AppError::Other(format!("Unknown protocol: {protocol}")));
    }
    let base = base_url.trim().trim_end_matches('/');
    if !(base.starts_with("https://") || base.starts_with("http://")) {
        return Err(AppError::Other(
            "Base URL must start with http:// or https://".into(),
        ));
    }
    let (url, headers) = catalog_request(base, api_key, protocol)?;
    let value = curl_json(&url, &headers, 20, None, proxy).await?;
    let mut models: Vec<RemoteModel> = extract_items(&value)
        .into_iter()
        .filter_map(|item| {
            let id = item_id(item)?;
            let mut metadata = parse_model_metadata(item);
            enrich_metadata(&mut metadata, provider, base);
            Some(RemoteModel { id, metadata })
        })
        .collect();
    models.sort_by(|left, right| left.id.cmp(&right.id));
    models.dedup_by(|left, right| left.id == right.id);
    if models.is_empty() {
        return Err(AppError::Other(
            "Models endpoint returned no model IDs".into(),
        ));
    }
    Ok(models)
}

/// Reads one model's metadata. Ollama and Ollama Cloud use `/api/show`; every
/// other endpoint uses its model list. A failure is returned so the caller can
/// cache an attempted (empty) entry without blocking a turn.
pub async fn fetch_model_metadata(
    base_url: &str,
    api_key: &str,
    protocol: &str,
    provider: &str,
    model_id: &str,
) -> Result<ModelMetadata, AppError> {
    let mut show_headers: Vec<String> = Vec::new();
    let trimmed_key = api_key.trim();
    if !trimmed_key.is_empty() {
        show_headers.push(format!("Authorization: Bearer {trimmed_key}"));
    }
    if provider == "ollama" || provider == "ollama-cloud" {
        let url = ollama_show_url(base_url)?;
        let body = serde_json::json!({ "model": model_id }).to_string();
        let value = curl_json(&url, &show_headers, 5, Some(&body), None).await?;
        return Ok(parse_ollama_show(&value));
    }
    let catalog = fetch_model_catalog(base_url, api_key, protocol, provider).await?;
    let metadata = catalog
        .into_iter()
        .find(|model| model.id == model_id)
        .map(|model| model.metadata)
        .unwrap_or_else(|| {
            let mut metadata = ModelMetadata {
                source: Some("models-endpoint".into()),
                ..ModelMetadata::default()
            };
            metadata.fetched_at = Some(crate::db::now_iso());
            metadata
        });
    if metadata.context_window.is_none() && protocol == "openai-completions" {
        if let Ok(url) = ollama_show_url(base_url) {
            let body = serde_json::json!({ "model": model_id }).to_string();
            if let Ok(value) = curl_json(&url, &show_headers, 5, Some(&body), None).await {
                let shown = parse_ollama_show(&value);
                if shown.context_window.is_some() {
                    return Ok(shown);
                }
            }
        }
    }
    Ok(metadata)
}

/// One best-effort discovery per model. The presence of a metadata entry is the
/// cache: success stores the parsed fields, failure stores an attempted empty
/// entry, so a broken endpoint is not hammered on every turn.
pub async fn ensure_model_metadata(
    db: &crate::db::Db,
    connection_id: &str,
    model_id: &str,
) -> Result<Option<ModelMetadata>, AppError> {
    let connection = db.model_connection_with_key(connection_id)?;
    if connection.protocol == "pi-native" || connection.protocol == "pi-oauth" {
        return Ok(None);
    }
    if connection.context_window.is_some() {
        return Ok(None);
    }
    if let Some(cached) = connection.model_metadata.get(model_id) {
        return Ok(Some(cached.clone()));
    }
    match fetch_model_metadata(
        &connection.base_url,
        &connection.api_key,
        &connection.protocol,
        &connection.provider,
        model_id,
    )
    .await
    {
        Ok(metadata) => {
            db.save_model_metadata(connection_id, model_id, &metadata)?;
            Ok(Some(metadata))
        }
        Err(error) => {
            eprintln!("[g-harness] model metadata for {model_id} was not discovered: {error}");
            let attempted = ModelMetadata {
                source: Some("unavailable".into()),
                fetched_at: Some(crate::db::now_iso()),
                ..ModelMetadata::default()
            };
            db.save_model_metadata(connection_id, model_id, &attempted)?;
            Ok(None)
        }
    }
}

fn catalog_request(
    base: &str,
    api_key: &str,
    protocol: &str,
) -> Result<(Url, Vec<String>), AppError> {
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
    Ok((url, headers))
}

fn ollama_show_url(base_url: &str) -> Result<Url, AppError> {
    let parsed = Url::parse(base_url.trim())
        .map_err(|error| AppError::Other(format!("Invalid Base URL: {error}")))?;
    let origin = parsed.origin();
    if origin.is_tuple() {
        Url::parse(&format!("{}/api/show", origin.ascii_serialization()))
            .map_err(|error| AppError::Other(format!("Invalid Ollama URL: {error}")))
    } else {
        Err(AppError::Other(
            "Ollama discovery needs an http(s) origin".into(),
        ))
    }
}

async fn curl_json(
    url: &Url,
    headers: &[String],
    timeout_secs: u64,
    body: Option<&str>,
    proxy: Option<&ProxyConfig>,
) -> Result<Value, AppError> {
    let curl = crate::mcp_registry::find_in_path("curl")
        .ok_or_else(|| AppError::Other("curl is required to fetch model metadata".into()))?;
    let mut command = Command::new(curl);
    if let Some(cfg) = proxy {
        crate::proxy_env::apply_proxy_to_curl_async(&mut command, cfg);
    }
    command
        .arg("-sS")
        .arg("--max-time")
        .arg(timeout_secs.to_string())
        .arg("-w")
        .arg("\n%{http_code}");
    if let Some(body) = body {
        command
            .arg("-X")
            .arg("POST")
            .arg("-H")
            .arg("Content-Type: application/json")
            .arg("-d")
            .arg(body);
    }
    for header in headers {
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
        .map_err(|error| AppError::Other(format!("Model metadata request failed: {error}")))?;
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if !output.status.success() {
        return Err(AppError::Other(format!(
            "Model metadata request failed: {}",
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
            "Model metadata endpoint returned {status}: {detail}"
        )));
    }
    serde_json::from_str(body.trim())
        .map_err(|_| AppError::Other("Model metadata endpoint returned invalid JSON".into()))
}

/// Tests HTTP(S) reachability using the saved corporate proxy and custom CA bundle.
pub async fn test_proxy_connection(url: &str, proxy: &ProxyConfig) -> Result<String, AppError> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err(AppError::Other(
            "Test URL must start with http:// or https://".into(),
        ));
    }
    let parsed =
        Url::parse(trimmed).map_err(|err| AppError::Other(format!("Invalid test URL: {err}")))?;
    let curl = crate::mcp_registry::find_in_path("curl")
        .ok_or_else(|| AppError::Other("curl is required to test proxy connectivity".into()))?;

    let started = std::time::Instant::now();
    let mut command = Command::new(curl);
    crate::proxy_env::apply_proxy_to_curl_async(&mut command, proxy);
    command
        .args(["-sS", "-I", "--max-time", "8", parsed.as_str()])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let output = command
        .output()
        .await
        .map_err(|err| AppError::Other(format!("Connection test failed: {err}")))?;
    let elapsed_ms = started.elapsed().as_millis();
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(AppError::Other(if stderr.is_empty() {
            format!("curl exited with {}", output.status)
        } else {
            stderr
        }));
    }
    let status_line = String::from_utf8_lossy(&output.stdout)
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("HTTP OK")
        .trim()
        .to_string();
    Ok(format!("{status_line} ({elapsed_ms} ms)"))
}

pub fn is_newer_semver(current: &str, latest: &str) -> bool {
    fn parse(v: &str) -> Option<(u64, u64, u64)> {
        let trimmed = v.trim().trim_start_matches(['v', 'V']);
        let base = trimmed.split('-').next().unwrap_or(trimmed);
        let mut parts = base.split('.');
        let major = parts.next()?.parse::<u64>().ok()?;
        let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
        let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
        Some((major, minor, patch))
    }
    match (parse(current), parse(latest)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
}

/// Checks GitHub Releases API for a newer version using configured proxy & CA bundle.
pub async fn check_github_release(
    repo: &str,
    current_version: &str,
    proxy: &ProxyConfig,
) -> Result<crate::models::UpdateCheckResult, AppError> {
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let curl = crate::mcp_registry::find_in_path("curl")
        .ok_or_else(|| AppError::Other("curl is required to check for updates".into()))?;
    let mut command = Command::new(curl);
    crate::proxy_env::apply_proxy_to_curl_async(&mut command, proxy);
    command
        .args([
            "-sS",
            "--max-time",
            "10",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            "User-Agent: g-harness",
            &url,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let output = command
        .output()
        .await
        .map_err(|err| AppError::Other(format!("Update check failed: {err}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(AppError::Other(if stderr.is_empty() {
            format!("Update check exited with {}", output.status)
        } else {
            stderr
        }));
    }
    let body: Value = serde_json::from_slice(&output.stdout)
        .map_err(|_| AppError::Other("Update check returned invalid JSON".into()))?;
    if let Some(msg) = body.get("message").and_then(Value::as_str) {
        if body.get("tag_name").is_none() {
            return Err(AppError::Other(format!("Update endpoint: {msg}")));
        }
    }
    let tag = body
        .get("tag_name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let release_url = body
        .get("html_url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let notes = body
        .get("body")
        .and_then(Value::as_str)
        .map(|s| s.chars().take(600).collect::<String>())
        .filter(|s| !s.trim().is_empty());
    let update_available = tag
        .as_deref()
        .is_some_and(|latest| is_newer_semver(current_version, latest));
    Ok(crate::models::UpdateCheckResult {
        current_version: current_version.to_string(),
        latest_version: tag,
        update_available,
        release_url,
        notes,
    })
}

/// Maps every provider shape the epic names onto one honest struct. Missing
/// fields stay `None`; a present capability list is allowed to say "no".
pub fn parse_model_metadata(item: &Value) -> ModelMetadata {
    let context_window = first_u64(
        item,
        &[
            "context_window",
            "context_length",
            "max_model_len",
            "input_token_limit",
            "inputTokenLimit",
            "max_input_tokens",
        ],
    )
    .or_else(|| nested_u64(item, "top_provider", "context_length"))
    .or_else(|| nested_u64(item, "limits", "context_window"));
    let max_tokens = first_u64(
        item,
        &[
            "max_output_tokens",
            "outputTokenLimit",
            "maxTokens",
            "max_tokens",
            "max_completion_tokens",
        ],
    )
    .or_else(|| nested_u64(item, "top_provider", "max_completion_tokens"));

    let capability_lists = capability_lists(item);
    let reasoning_listed = capability_lists
        .iter()
        .any(|(kind, _)| *kind == CapabilityKind::Reasoning);
    let vision_listed = capability_lists
        .iter()
        .any(|(kind, _)| *kind == CapabilityKind::Vision);
    let reasoning = bool_field(item, &["supports_reasoning", "reasoning"]).or_else(|| {
        reasoning_listed.then(|| {
            capability_lists.iter().any(|(kind, values)| {
                *kind == CapabilityKind::Reasoning
                    && values
                        .iter()
                        .any(|value| value.contains("thinking") || value.contains("reasoning"))
            })
        })
    });
    let vision = bool_field(item, &["supports_vision", "vision"]).or_else(|| {
        vision_listed.then(|| {
            capability_lists.iter().any(|(kind, values)| {
                *kind == CapabilityKind::Vision
                    && values
                        .iter()
                        .any(|value| value.contains("image") || value.contains("vision"))
            })
        })
    });

    let context_window = context_window.filter(|value| *value > 0);
    let max_tokens = max_tokens.filter(|value| *value > 0);
    let source = if item.get("max_model_len").is_some() {
        Some("vllm")
    } else if item.get("inputTokenLimit").is_some() {
        Some("gemini")
    } else if item.get("max_input_tokens").is_some() {
        Some("anthropic")
    } else if item.get("context_length").is_some() || item.get("top_provider").is_some() {
        Some("openrouter")
    } else if context_window.is_some() || max_tokens.is_some() {
        Some("models-endpoint")
    } else {
        None
    }
    .map(str::to_string);

    ModelMetadata {
        context_window,
        max_tokens,
        reasoning,
        vision,
        source,
        fetched_at: None,
    }
}

/// Ollama's `/api/show` shape: `model_info["<arch>.context_length"]` plus a
/// capability string list (`thinking`, `vision`, `tools`, ...).
pub fn parse_ollama_show(value: &Value) -> ModelMetadata {
    let context_window = value
        .get("model_info")
        .and_then(Value::as_object)
        .and_then(|info| {
            info.iter()
                .filter(|(key, _)| {
                    key.as_str() == "context_length" || key.ends_with(".context_length")
                })
                .filter_map(|(_, value)| positive_u64(value))
                .max()
        });
    let capabilities = string_list(value.get("capabilities"));
    let reasoning = Some(
        capabilities
            .iter()
            .any(|capability| capability.contains("thinking") || capability.contains("reasoning")),
    );
    let vision = Some(
        capabilities
            .iter()
            .any(|capability| capability.contains("vision") || capability.contains("image")),
    );
    ModelMetadata {
        context_window,
        max_tokens: None,
        reasoning,
        vision,
        source: Some("ollama-api-show".into()),
        fetched_at: Some(crate::db::now_iso()),
    }
}

fn enrich_metadata(metadata: &mut ModelMetadata, provider: &str, base_url: &str) {
    if metadata.source.is_none() {
        metadata.source = Some(
            if provider == "ollama" || provider == "ollama-cloud" || base_url.contains("ollama") {
                "ollama"
            } else {
                "models-endpoint"
            }
            .to_string(),
        );
    }
    metadata.fetched_at = Some(crate::db::now_iso());
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CapabilityKind {
    Reasoning,
    Vision,
}

fn capability_lists(item: &Value) -> Vec<(CapabilityKind, Vec<String>)> {
    let mut lists = Vec::new();
    if let Some(values) = item.get("capabilities") {
        let values = string_list(Some(values));
        if !values.is_empty() {
            lists.push((CapabilityKind::Reasoning, values.clone()));
            lists.push((CapabilityKind::Vision, values));
        }
    }
    if let Some(values) = item.get("supported_parameters") {
        let values = string_list(Some(values));
        if !values.is_empty() {
            lists.push((CapabilityKind::Reasoning, values));
        }
    }
    for key in ["input_modalities", "modalities"] {
        if let Some(values) = item.get(key) {
            let values = string_list(Some(values));
            if !values.is_empty() {
                lists.push((CapabilityKind::Vision, values));
            }
        }
    }
    if let Some(values) = item
        .get("architecture")
        .and_then(|architecture| architecture.get("input_modalities"))
    {
        let values = string_list(Some(values));
        if !values.is_empty() {
            lists.push((CapabilityKind::Vision, values));
        }
    }
    lists
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(|value| value.trim().to_ascii_lowercase())
            .filter(|value| !value.is_empty())
            .collect(),
        Some(Value::String(value)) => vec![value.trim().to_ascii_lowercase()],
        _ => Vec::new(),
    }
}

fn bool_field(item: &Value, keys: &[&str]) -> Option<bool> {
    keys.iter()
        .find_map(|key| item.get(*key).and_then(Value::as_bool))
}

fn first_u64(item: &Value, keys: &[&str]) -> Option<u64> {
    keys.iter()
        .find_map(|key| item.get(*key).and_then(positive_u64))
}

fn nested_u64(item: &Value, outer: &str, inner: &str) -> Option<u64> {
    item.get(outer)
        .and_then(|value| value.get(inner))
        .and_then(positive_u64)
}

fn positive_u64(value: &Value) -> Option<u64> {
    let parsed = value
        .as_u64()
        .or_else(|| value.as_f64().map(|value| value as u64))
        .or_else(|| value.as_str().and_then(|value| value.trim().parse().ok()));
    parsed.filter(|value| *value > 0)
}

/// Items from OpenAI (`data`), Gemini (`models`) or a bare array.
fn extract_items(value: &Value) -> Vec<&Value> {
    if let Some(items) = value.get("data").and_then(Value::as_array) {
        return items.iter().collect();
    }
    if let Some(items) = value.get("models").and_then(Value::as_array) {
        return items.iter().collect();
    }
    value
        .as_array()
        .map(|items| items.iter().collect())
        .unwrap_or_default()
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

#[cfg(test)]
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
    fn parses_openrouter_metadata() {
        let metadata = parse_model_metadata(&serde_json::json!({
            "id": "deepseek/deepseek-v4",
            "context_length": 1_048_576,
            "top_provider": { "context_length": 1_048_576 },
            "architecture": { "input_modalities": ["text", "image"] },
            "supported_parameters": ["temperature", "reasoning"]
        }));
        assert_eq!(metadata.context_window, Some(1_048_576));
        assert_eq!(metadata.reasoning, Some(true));
        assert_eq!(metadata.vision, Some(true));
        assert_eq!(metadata.source.as_deref(), Some("openrouter"));
    }

    #[test]
    fn parses_vllm_gemini_and_anthropic_windows() {
        let vllm = parse_model_metadata(&serde_json::json!({
            "id": "qwen",
            "max_model_len": 262_144,
            "max_output_tokens": 32_768
        }));
        assert_eq!(vllm.context_window, Some(262_144));
        assert_eq!(vllm.max_tokens, Some(32_768));
        assert_eq!(vllm.source.as_deref(), Some("vllm"));

        let gemini = parse_model_metadata(&serde_json::json!({
            "name": "models/gemini-3-pro",
            "inputTokenLimit": 1_048_576,
            "outputTokenLimit": 65_536
        }));
        assert_eq!(gemini.context_window, Some(1_048_576));
        assert_eq!(gemini.max_tokens, Some(65_536));
        assert_eq!(gemini.source.as_deref(), Some("gemini"));

        let anthropic = parse_model_metadata(&serde_json::json!({
            "id": "claude-sonnet",
            "max_input_tokens": 200_000,
            "max_tokens": 8_192
        }));
        assert_eq!(anthropic.context_window, Some(200_000));
        assert_eq!(anthropic.max_tokens, Some(8_192));
        assert_eq!(anthropic.source.as_deref(), Some("anthropic"));
    }

    #[test]
    fn parses_ollama_show_capabilities() {
        let metadata = parse_ollama_show(&serde_json::json!({
            "model_info": {
                "general.architecture": "deepseek_v41",
                "deepseek_v41.context_length": 1_048_576
            },
            "capabilities": ["completion", "thinking", "vision"]
        }));
        assert_eq!(metadata.context_window, Some(1_048_576));
        assert_eq!(metadata.reasoning, Some(true));
        assert_eq!(metadata.vision, Some(true));
        assert_eq!(metadata.source.as_deref(), Some("ollama-api-show"));
        assert!(metadata.fetched_at.is_some());
    }

    #[test]
    fn unknown_metadata_is_empty_not_a_guess() {
        let metadata = parse_model_metadata(&serde_json::json!({ "id": "mystery" }));
        assert_eq!(metadata, crate::models::ModelMetadata::default());
    }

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
    fn fetches_model_metadata_from_models_endpoint() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener");
        let port = listener.local_addr().expect("addr").port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut buffer = [0u8; 2048];
            let read = stream.read(&mut buffer).expect("read");
            let request = String::from_utf8_lossy(&buffer[..read]).to_string();
            assert!(request.starts_with("GET /v1/models"), "{request}");
            let body = r#"{"data":[{"id":"deepseek-v41","context_length":1048576}]}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        });
        let runtime = tokio::runtime::Runtime::new().expect("runtime");
        let metadata = runtime
            .block_on(fetch_model_metadata(
                &format!("http://127.0.0.1:{port}/v1"),
                "",
                "openai-completions",
                "custom",
                "deepseek-v41",
            ))
            .expect("metadata");
        server.join().expect("server");
        assert_eq!(metadata.context_window, Some(1_048_576));
    }

    #[test]
    fn ollama_show_404_is_an_error_for_the_caller_to_cache() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener");
        let port = listener.local_addr().expect("addr").port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut buffer = [0u8; 4096];
            let read = stream.read(&mut buffer).expect("read");
            let request = String::from_utf8_lossy(&buffer[..read]).to_string();
            assert!(request.starts_with("POST /api/show"), "{request}");
            assert!(request.contains("\"model\":\"deepseek-v41\""), "{request}");
            let body = r#"{"error":"not found"}"#;
            let response = format!(
                "HTTP/1.1 404 Not Found\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        });
        let runtime = tokio::runtime::Runtime::new().expect("runtime");
        let error = runtime
            .block_on(fetch_model_metadata(
                &format!("http://127.0.0.1:{port}/v1"),
                "",
                "openai-completions",
                "ollama",
                "deepseek-v41",
            ))
            .expect_err("404 is cached by the caller");
        server.join().expect("server");
        assert!(error.to_string().contains("404"), "{error}");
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

    #[test]
    fn custom_openai_connection_falls_back_to_ollama_show_when_models_omit_window() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener");
        let port = listener.local_addr().expect("addr").port();
        let server = std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().expect("accept");
                let mut buffer = [0u8; 2048];
                let read = stream.read(&mut buffer).expect("read");
                let req = String::from_utf8_lossy(&buffer[..read]);
                let body = if req.starts_with("POST /api/show") {
                    r#"{"model_info":{"deepseek_v41.context_length":1048576},"capabilities":["completion","thinking","vision"]}"#
                } else {
                    r#"{"data":[{"id":"deepseek-v4.1-flash:1017"}]}"#
                };
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        let runtime = tokio::runtime::Runtime::new().expect("runtime");
        let meta = runtime
            .block_on(fetch_model_metadata(
                &format!("http://127.0.0.1:{port}/v1"),
                "test-key",
                "openai-completions",
                "custom",
                "deepseek-v4.1-flash:1017",
            ))
            .expect("metadata");
        server.join().expect("server");
        assert_eq!(meta.context_window, Some(1_048_576));
        assert_eq!(meta.reasoning, Some(true));
        assert_eq!(meta.vision, Some(true));
    }

    #[test]
    fn semver_comparison_recognizes_newer_versions() {
        assert!(is_newer_semver("0.1.0", "v0.2.0"));
        assert!(is_newer_semver("0.1.0", "0.1.1"));
        assert!(!is_newer_semver("0.1.0", "0.1.0"));
        assert!(!is_newer_semver("0.2.0", "v0.1.9"));
        assert!(!is_newer_semver("0.1.0", "invalid"));
    }
}

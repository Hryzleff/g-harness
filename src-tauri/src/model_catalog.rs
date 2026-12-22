//! Discovers a native provider's models through `pi --list-models`, using a
//! private agent directory and the provider's own key or managed OAuth file.

use std::path::Path;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::db::Db;
use crate::error::AppError;
use crate::models::{ModelConnection, ModelConnectionInput, ModelMetadata};
use crate::provider_presets;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PiCatalogModel {
    pub provider: String,
    pub id: String,
    pub context_window: Option<u64>,
    pub max_tokens: Option<u64>,
    pub reasoning: bool,
    pub vision: bool,
}

/// Parses the fixed-width table printed by `pi --list-models`. Header and
/// non-row lines are ignored; ANSI escapes are stripped first.
pub fn parse_pi_list_models(output: &str) -> Vec<PiCatalogModel> {
    let ansi = Regex::new(r"\x1b\[[0-9;?]*[ -/]*[@-~]").expect("ansi regex");
    let row = Regex::new(
        r"^(?P<provider>\S+)\s{2,}(?P<model>\S+)\s{2,}(?P<context>\S+)\s{2,}(?P<max>\S+)\s{2,}(?P<thinking>yes|no)\s{2,}(?P<images>yes|no)\s*$",
    )
    .expect("row regex");
    output
        .lines()
        .map(|line| ansi.replace_all(line, "").to_string())
        .filter_map(|line| {
            let captures = row.captures(&line)?;
            Some(PiCatalogModel {
                provider: captures["provider"].to_string(),
                id: captures["model"].to_string(),
                context_window: parse_tokens(&captures["context"]),
                max_tokens: parse_tokens(&captures["max"]),
                reasoning: &captures["thinking"] == "yes",
                vision: &captures["images"] == "yes",
            })
        })
        .collect()
}

fn parse_tokens(value: &str) -> Option<u64> {
    let value = value.trim();
    if value.is_empty() || value == "-" {
        return None;
    }
    let lower = value.to_ascii_lowercase();
    let (number, multiplier) = match lower.chars().last() {
        Some('k') => (&lower[..lower.len() - 1], 1_000.0),
        Some('m') => (&lower[..lower.len() - 1], 1_000_000.0),
        _ => (lower.as_str(), 1.0),
    };
    number
        .parse::<f64>()
        .ok()
        .map(|number| (number * multiplier).round() as u64)
        .filter(|value| *value > 0)
}

/// Runs pi with an owned agent directory. Returns the raw table so a caller can
/// show the exact diagnostic when no model matches.
pub async fn list_models(
    config_dir: &Path,
    connection: &ModelConnection,
    proxy: &crate::models::ProxyConfig,
) -> Result<Vec<PiCatalogModel>, AppError> {
    let preset = provider_presets::api_preset(&connection.provider)
        .or_else(|| provider_presets::oauth_preset(&connection.provider))
        .ok_or_else(|| AppError::Other(format!("Unknown provider: {}", connection.provider)))?;
    let binary = crate::pi_bridge::resolve_pi_binary().ok_or_else(|| {
        AppError::Other(crate::pi_bridge::missing_pi_detail(
            None,
            None,
            &crate::pi_bridge::probe_agent_dir(config_dir),
        ))
    })?;
    let run_root = config_dir
        .join("runtime")
        .join("catalog")
        .join(uuid::Uuid::new_v4().to_string());
    let agent_dir = run_root.join("agent");
    std::fs::create_dir_all(&agent_dir)?;

    let oauth = connection.protocol == provider_presets::OAUTH_PROTOCOL;
    if oauth {
        crate::auth_store::copy_managed_to(&agent_dir, config_dir)?;
    }

    let mut command = crate::pi_bridge::pi_command(&binary);
    crate::pi_bridge::apply_spawn_env_with_config(&mut command, proxy);
    command
        .env("PI_CODING_AGENT_DIR", &agent_dir)
        .env_remove("PI_OFFLINE");
    command
        .arg("--list-models")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    if !oauth {
        if let Some(env) = preset.env_var {
            command.env(env, connection.api_key.trim());
        }
    }
    let output = tokio::time::timeout(std::time::Duration::from_secs(45), command.output())
        .await
        .map_err(|_| AppError::Other("Model catalog probe timed out".into()))?
        .map_err(|error| AppError::Other(format!("Model catalog probe failed: {error}")))?;
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let _ = std::fs::remove_dir_all(run_root);
    if !output.status.success() {
        return Err(AppError::Other(format!(
            "Model catalog probe failed: {}",
            if stderr.is_empty() {
                output.status.to_string()
            } else {
                stderr
            }
        )));
    }
    let models: Vec<_> = parse_pi_list_models(&stdout)
        .into_iter()
        .filter(|model| model.provider == connection.provider)
        .collect();
    if models.is_empty() {
        let detail: String = stdout.trim().chars().take(500).collect();
        return Err(AppError::Other(format!(
            "Runtime reported no models for {}: {detail}",
            connection.provider
        )));
    }
    Ok(models)
}

/// Persists the discovered model IDs and metadata on the connection and returns
/// the catalog rows for the UI.
pub async fn discover_and_save(
    db: &Db,
    config_dir: &Path,
    connection_id: &str,
) -> Result<Vec<PiCatalogModel>, AppError> {
    let connection = db.model_connection_with_key(connection_id)?;
    let proxy = db.get_proxy_config().unwrap_or_default();
    let mut models = if provider_presets::is_native_protocol(&connection.protocol) {
        list_models(config_dir, &connection, &proxy).await?
    } else {
        crate::connections::fetch_model_catalog_with_proxy(
            &connection.base_url,
            &connection.api_key,
            &connection.protocol,
            &connection.provider,
            Some(&proxy),
        )
        .await?
        .into_iter()
        .map(|model| PiCatalogModel {
            provider: connection.provider.clone(),
            id: model.id,
            context_window: model.metadata.context_window,
            max_tokens: model.metadata.max_tokens,
            reasoning: model.metadata.reasoning.unwrap_or(false),
            vision: model.metadata.vision.unwrap_or(false),
        })
        .collect()
    };
    // Ollama's `/v1/models` often omits the window; `/api/show` is the
    // authoritative source. Cap the extra work so a large local library does
    // not turn discovery into a minute-long scan.
    if connection.provider == "ollama" || connection.provider == "ollama-cloud" {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        for model in &mut models {
            if model.context_window.is_some() {
                continue;
            }
            if std::time::Instant::now() >= deadline {
                break;
            }
            if let Ok(Ok(metadata)) = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                crate::connections::fetch_model_metadata(
                    &connection.base_url,
                    &connection.api_key,
                    &connection.protocol,
                    &connection.provider,
                    &model.id,
                ),
            )
            .await
            {
                model.context_window = metadata.context_window;
                model.max_tokens = metadata.max_tokens.or(model.max_tokens);
                model.reasoning = metadata.reasoning.unwrap_or(model.reasoning);
                model.vision = metadata.vision.unwrap_or(model.vision);
            }
        }
    }
    let ids: Vec<String> = models.iter().map(|model| model.id.clone()).collect();
    let default_model_id = connection
        .default_model_id
        .clone()
        .filter(|id| ids.iter().any(|candidate| candidate == id))
        .or_else(|| ids.first().cloned());
    db.upsert_model_connection(&ModelConnectionInput {
        id: Some(connection.id.clone()),
        name: connection.name.clone(),
        provider: connection.provider.clone(),
        protocol: connection.protocol.clone(),
        base_url: connection.base_url.clone(),
        api_key: None,
        models: ids,
        default_model_id,
        context_window: connection.context_window,
    })?;
    for model in &models {
        db.save_model_metadata(
            connection_id,
            &model.id,
            &ModelMetadata {
                context_window: model.context_window,
                max_tokens: model.max_tokens,
                reasoning: Some(model.reasoning),
                vision: Some(model.vision),
                source: Some("pi-catalog".into()),
                fetched_at: Some(crate::db::now_iso()),
            },
        )?;
    }
    Ok(models)
}

/// Creates a connection for an OAuth provider after a successful login, then
/// fills it from pi's catalog.
pub async fn connect_oauth_provider(
    db: &Db,
    config_dir: &Path,
    provider: &str,
) -> Result<crate::models::ModelConnection, AppError> {
    let preset = provider_presets::oauth_preset(provider)
        .ok_or_else(|| AppError::Other(format!("Unknown OAuth provider: {provider}")))?;
    let existing = db.model_connections()?.into_iter().find(|connection| {
        connection.provider == provider && connection.protocol == provider_presets::OAUTH_PROTOCOL
    });
    let connection = db.upsert_model_connection(&ModelConnectionInput {
        id: existing.as_ref().map(|connection| connection.id.clone()),
        name: existing
            .as_ref()
            .map(|connection| connection.name.clone())
            .unwrap_or_else(|| preset.label.to_string()),
        provider: provider.to_string(),
        protocol: provider_presets::OAUTH_PROTOCOL.to_string(),
        base_url: String::new(),
        api_key: None,
        models: existing
            .as_ref()
            .map(|connection| connection.models.clone())
            .unwrap_or_default(),
        default_model_id: existing
            .as_ref()
            .and_then(|connection| connection.default_model_id.clone()),
        context_window: existing
            .as_ref()
            .and_then(|connection| connection.context_window),
    })?;
    discover_and_save(db, config_dir, &connection.id).await?;
    db.model_connection(&connection.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "provider  model                 context  max-out  thinking  images\n\
openai    gpt-5                 400K     128K     yes       yes\n\
ollama    qwen2.5-coder:7b      1M       16K      no        no\n";

    #[test]
    fn parses_pi_table_rows_and_capabilities() {
        let rows = parse_pi_list_models(TABLE);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].provider, "openai");
        assert_eq!(rows[0].id, "gpt-5");
        assert_eq!(rows[0].context_window, Some(400_000));
        assert_eq!(rows[0].max_tokens, Some(128_000));
        assert!(rows[0].reasoning);
        assert!(rows[0].vision);
        assert_eq!(rows[1].context_window, Some(1_000_000));
        assert!(!rows[1].reasoning);
        assert!(!rows[1].vision);
    }

    #[test]
    fn strips_ansi_and_ignores_noise() {
        let rows = parse_pi_list_models(
            "\x1b[32mprovider  model  context  max-out  thinking  images\x1b[0m\n\
\x1b[32mdeepseek  deepseek-chat  128K  16K  yes  no\x1b[0m\n\
No models available.\n",
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, "deepseek-chat");
    }

    #[test]
    fn decimal_suffixes_are_parsed() {
        assert_eq!(parse_tokens("65.5K"), Some(65_500));
        assert_eq!(parse_tokens("1.5M"), Some(1_500_000));
        assert_eq!(parse_tokens("—"), None);
    }
}

//! Signed in-app auto-updater backed by `tauri-plugin-updater`.
//!
//! One unified update path for both background checks (driving the Sidebar
//! "Update" button) and explicit checks from Settings → Runtime:
//! - Honors corporate proxy configuration from SQLite (`ProxyConfig`), while
//!   never routing loopback endpoints through a proxy.
//! - Supports optional `G_HARNESS_UPDATER_ENDPOINT` override for corporate
//!   mirrors or loopback testing.
//! - Shuts down live `pi` children and background tasks before Windows NSIS
//!   exits so installer file replacement never hits binary locks.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use tauri_plugin_updater::{Update, Updater, UpdaterExt};
use url::Url;

use crate::bg_tasks::BgTaskManager;
use crate::error::AppError;
use crate::models::ProxyConfig;
use crate::pi_pool::PiPool;

pub const APP_UPDATE_EVENT: &str = "app-update-progress";
const UPDATER_CHECK_TIMEOUT: Duration = Duration::from_secs(20);
const UPDATER_DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(600);
const PROGRESS_EMIT_STEP_BYTES: u64 = 128 * 1024;
const ENDPOINT_OVERRIDE_ENV: &str = "G_HARNESS_UPDATER_ENDPOINT";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateInfo {
    pub current_version: String,
    pub available: bool,
    pub version: Option<String>,
    pub notes: Option<String>,
    pub pub_date: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateProgress {
    pub stage: String,
    pub version: String,
    pub downloaded: u64,
    pub total: Option<u64>,
    pub percent: Option<u8>,
}

#[derive(Default)]
pub struct PendingUpdate(Mutex<Option<Update>>);

impl PendingUpdate {
    pub fn store(&self, update: Option<Update>) {
        if let Ok(mut guard) = self.0.lock() {
            *guard = update;
        }
    }

    pub fn clone_current(&self) -> Option<Update> {
        self.0.lock().ok().and_then(|guard| guard.clone())
    }
}

fn is_loopback_url(url: &Url) -> bool {
    matches!(
        url.host_str().map(str::to_ascii_lowercase).as_deref(),
        Some("localhost" | "127.0.0.1" | "::1" | "[::1]")
    )
}

fn parse_override_endpoint(raw: &str) -> Result<Option<Url>, AppError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let url = Url::parse(trimmed)
        .map_err(|err| AppError::Other(format!("Invalid {ENDPOINT_OVERRIDE_ENV} URL: {err}")))?;
    if url.scheme() == "https" || (url.scheme() == "http" && is_loopback_url(&url)) {
        Ok(Some(url))
    } else {
        Err(AppError::Other(format!(
            "{ENDPOINT_OVERRIDE_ENV} must use https:// (or http:// on loopback)"
        )))
    }
}

fn resolve_proxy_url(
    cfg: &ProxyConfig,
    endpoint_is_loopback: bool,
) -> Result<Option<Url>, AppError> {
    if endpoint_is_loopback {
        return Ok(None);
    }
    let candidate = [cfg.https_proxy.trim(), cfg.http_proxy.trim()]
        .into_iter()
        .find(|value| !value.is_empty());
    match candidate {
        Some(raw) => Url::parse(raw)
            .map(Some)
            .map_err(|err| AppError::Other(format!("Invalid updater proxy URL '{raw}': {err}"))),
        None => Ok(None),
    }
}

fn compute_percent(downloaded: u64, total: Option<u64>) -> Option<u8> {
    let total = total.filter(|&t| t > 0)?;
    let pct = downloaded.saturating_mul(100) / total;
    Some(pct.min(100) as u8)
}

fn format_notes(body: Option<&str>) -> Option<String> {
    body.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(1_200).collect())
}

fn info_from_update(update: Option<&Update>) -> AppUpdateInfo {
    let current_version = env!("CARGO_PKG_VERSION").to_string();
    match update {
        Some(u) => AppUpdateInfo {
            current_version,
            available: true,
            version: Some(u.version.clone()),
            notes: format_notes(u.body.as_deref()),
            pub_date: u.date.map(|d| d.to_string()),
        },
        None => AppUpdateInfo {
            current_version,
            available: false,
            version: None,
            notes: None,
            pub_date: None,
        },
    }
}

fn build_updater(
    app: &AppHandle,
    proxy: &ProxyConfig,
    pool: Arc<PiPool>,
    bg_tasks: Arc<BgTaskManager>,
) -> Result<Updater, AppError> {
    let override_raw = std::env::var(ENDPOINT_OVERRIDE_ENV).unwrap_or_default();
    let override_url = parse_override_endpoint(&override_raw)?;
    let is_loopback = override_url.as_ref().is_some_and(is_loopback_url);

    let mut builder = app
        .updater_builder()
        .timeout(UPDATER_DOWNLOAD_TIMEOUT)
        .on_before_exit(move || {
            bg_tasks.kill_all();
            pool.drop_all();
        });

    if let Some(url) = override_url {
        builder = builder.endpoints(vec![url]).map_err(|err| {
            AppError::Other(format!("Failed to configure updater endpoint: {err}"))
        })?;
    }

    if is_loopback {
        builder = builder.no_proxy();
    } else if let Some(proxy_url) = resolve_proxy_url(proxy, false)? {
        builder = builder.proxy(proxy_url);
    }

    builder
        .build()
        .map_err(|err| AppError::Other(format!("Failed to initialize updater: {err}")))
}

pub async fn check(
    app: &AppHandle,
    proxy: &ProxyConfig,
    pending: &PendingUpdate,
    pool: Arc<PiPool>,
    bg_tasks: Arc<BgTaskManager>,
) -> Result<AppUpdateInfo, AppError> {
    let updater = build_updater(app, proxy, pool, bg_tasks)?;
    let found = tokio::time::timeout(UPDATER_CHECK_TIMEOUT, updater.check())
        .await
        .map_err(|_| {
            AppError::Other(format!(
                "Update check timed out after {}s",
                UPDATER_CHECK_TIMEOUT.as_secs()
            ))
        })?
        .map_err(|err| AppError::Other(format!("Update check failed: {err}")))?;
    let info = info_from_update(found.as_ref());
    pending.store(found);
    Ok(info)
}

pub async fn download_and_install(
    app: &AppHandle,
    pending: &PendingUpdate,
    pool: &PiPool,
) -> Result<AppUpdateInfo, AppError> {
    if pool.has_any_busy() {
        return Err(AppError::Other(
            "Wait for active agent turns to finish before installing an update".into(),
        ));
    }
    let update = pending.clone_current().ok_or_else(|| {
        AppError::Other("No pending update available; check for updates first".into())
    })?;
    let version = update.version.clone();
    let info = info_from_update(Some(&update));

    let _ = app.emit(
        APP_UPDATE_EVENT,
        AppUpdateProgress {
            stage: "downloading".into(),
            version: version.clone(),
            downloaded: 0,
            total: None,
            percent: Some(0),
        },
    );

    let app_chunk = app.clone();
    let version_chunk = version.clone();
    let mut downloaded: u64 = 0;
    let mut last_percent: Option<u8> = Some(0);
    let mut last_emitted_bytes: u64 = 0;

    let app_finish = app.clone();
    let version_finish = version.clone();

    update
        .download_and_install(
            move |chunk_len, content_len| {
                downloaded = downloaded.saturating_add(chunk_len as u64);
                let pct = compute_percent(downloaded, content_len);
                let should_emit = pct != last_percent
                    || downloaded.saturating_sub(last_emitted_bytes) >= PROGRESS_EMIT_STEP_BYTES;
                if should_emit {
                    last_percent = pct;
                    last_emitted_bytes = downloaded;
                    let _ = app_chunk.emit(
                        APP_UPDATE_EVENT,
                        AppUpdateProgress {
                            stage: "downloading".into(),
                            version: version_chunk.clone(),
                            downloaded,
                            total: content_len,
                            percent: pct,
                        },
                    );
                }
            },
            move || {
                let _ = app_finish.emit(
                    APP_UPDATE_EVENT,
                    AppUpdateProgress {
                        stage: "installing".into(),
                        version: version_finish,
                        downloaded: 0,
                        total: None,
                        percent: Some(100),
                    },
                );
            },
        )
        .await
        .map_err(|err| AppError::Other(format!("Update install failed: {err}")))?;

    pending.store(None);
    let _ = app.emit(
        APP_UPDATE_EVENT,
        AppUpdateProgress {
            stage: "ready".into(),
            version,
            downloaded: 0,
            total: None,
            percent: Some(100),
        },
    );
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_percent_handles_bounds_and_unknown_total() {
        assert_eq!(compute_percent(100, None), None);
        assert_eq!(compute_percent(100, Some(0)), None);
        assert_eq!(compute_percent(0, Some(1000)), Some(0));
        assert_eq!(compute_percent(420, Some(1000)), Some(42));
        assert_eq!(compute_percent(1500, Some(1000)), Some(100));
    }

    #[test]
    fn override_endpoint_requires_https_except_loopback() {
        assert_eq!(parse_override_endpoint("  ").unwrap(), None);
        assert!(
            parse_override_endpoint("https://mirror.corp.local/latest.json")
                .unwrap()
                .is_some()
        );
        assert!(
            parse_override_endpoint("http://127.0.0.1:41234/latest.json")
                .unwrap()
                .is_some()
        );
        assert!(parse_override_endpoint("http://localhost:8080/latest.json")
            .unwrap()
            .is_some());
        assert!(parse_override_endpoint("http://example.com/latest.json").is_err());
    }

    #[test]
    fn proxy_url_prefers_https_and_skips_loopback() {
        let cfg = ProxyConfig {
            http_proxy: "http://proxy.corp:8080".into(),
            https_proxy: "https://secure-proxy.corp:8443".into(),
            no_proxy: String::new(),
            ca_bundle_path: String::new(),
        };
        assert_eq!(
            resolve_proxy_url(&cfg, false)
                .unwrap()
                .map(|u| u.to_string()),
            Some("https://secure-proxy.corp:8443/".to_string())
        );
        assert_eq!(resolve_proxy_url(&cfg, true).unwrap(), None);

        let http_only = ProxyConfig {
            http_proxy: "http://proxy.corp:8080".into(),
            ..ProxyConfig::default()
        };
        assert_eq!(
            resolve_proxy_url(&http_only, false)
                .unwrap()
                .map(|u| u.to_string()),
            Some("http://proxy.corp:8080/".to_string())
        );
    }
}

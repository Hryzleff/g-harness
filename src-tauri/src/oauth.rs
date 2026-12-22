//! Hermetic OAuth through `pi auth login`. pi refuses piped stdin, so the login
//! runs in a real pseudo-terminal; this module streams its output, accepts a
//! pasted redirect URL or code, and merges the private auth.json back.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, PtySize};
use regex::Regex;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::error::AppError;
use crate::provider_presets;

pub const OAUTH_EVENT: &str = "provider://oauth";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OAuthEvent {
    pub provider: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_code: Option<String>,
    pub done: bool,
    pub success: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl OAuthEvent {
    fn status(provider: &str, text: &str) -> Self {
        Self {
            provider: provider.to_string(),
            kind: "status".into(),
            text: Some(text.to_string()),
            url: None,
            user_code: None,
            done: false,
            success: false,
            message: None,
        }
    }

    fn done(provider: &str, success: bool, message: &str) -> Self {
        Self {
            provider: provider.to_string(),
            kind: "done".into(),
            text: None,
            url: None,
            user_code: None,
            done: true,
            success,
            message: Some(message.to_string()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OAuthStatus {
    pub status: String,
    pub provider: String,
    #[serde(default)]
    pub auth_type: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

struct Session {
    writer: Mutex<Box<dyn Write + Send>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
}

#[derive(Default)]
pub struct OAuthManager {
    sessions: Mutex<HashMap<String, Session>>,
}

impl OAuthManager {
    pub fn is_running(&self, provider: &str) -> bool {
        self.sessions.lock().unwrap().contains_key(provider)
    }

    fn insert(&self, provider: String, session: Session) {
        self.sessions.lock().unwrap().insert(provider, session);
    }

    fn remove(&self, provider: &str) -> Option<Session> {
        self.sessions.lock().unwrap().remove(provider)
    }
}

#[derive(Default)]
pub struct OAuthLineBuffer {
    pending: String,
}

impl OAuthLineBuffer {
    pub fn push(&mut self, chunk: &str) -> Vec<String> {
        self.pending.push_str(chunk);
        let mut lines = Vec::new();
        while let Some(index) = self.pending.find('\n') {
            let line: String = self.pending.drain(..=index).collect();
            lines.push(line.trim_end_matches(['\r', '\n']).to_string());
        }
        lines
    }

    /// The tail after the last newline. pi writes interactive prompts without a
    /// trailing newline, so the reader has to inspect this text too.
    pub fn pending(&self) -> &str {
        &self.pending
    }
}

/// Answers pi's pre-login prompts once per prompt occurrence. The key is the
/// prompt kind, not the full tail: the tail can keep growing while the same
/// prompt is still waiting for input.
#[derive(Default)]
pub struct PromptResponder {
    answered: Option<&'static str>,
}

impl PromptResponder {
    pub fn observe(&mut self, text: &str) -> Option<&'static str> {
        let lower = strip_ansi(text).to_ascii_lowercase();
        let prompt = if lower.contains("select 1-") {
            Some(("select", "1"))
        } else if lower.contains("enterprise domain") {
            Some(("enterprise", ""))
        } else {
            None
        };
        match prompt {
            Some((key, answer)) => {
                if self.answered == Some(key) {
                    None
                } else {
                    self.answered = Some(key);
                    Some(answer)
                }
            }
            None => {
                self.answered = None;
                None
            }
        }
    }
}

/// Removes a private OAuth agent directory on every exit path, including the
/// `?` failures in `check_provider_auth`.
struct TempOauthDir {
    path: PathBuf,
}

impl TempOauthDir {
    fn new(path: PathBuf) -> Self {
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn into_path(self) -> PathBuf {
        let path = self.path.clone();
        std::mem::forget(self);
        path
    }
}

impl Drop for TempOauthDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn write_prompt_answer(app: &AppHandle, provider: &str, answer: &str) {
    if let Some(state) = app.try_state::<crate::AppState>() {
        let sessions = state.oauth.sessions.lock().unwrap();
        if let Some(session) = sessions.get(provider) {
            let mut writer = session.writer.lock().unwrap();
            let _ = writer.write_all(format!("{answer}\r").as_bytes());
            let _ = writer.flush();
        }
    }
}

pub fn strip_ansi(input: &str) -> String {
    let ansi = Regex::new(r"\x1b\[[0-9;?]*[ -/]*[@-~]").expect("ansi regex");
    ansi.replace_all(input, "").to_string()
}

/// Turns one complete terminal line into a typed event. URLs and device codes
/// are clean; the rest is an output line for the login log.
pub fn parse_oauth_line(provider: &str, line: &str) -> OAuthEvent {
    let clean = strip_ansi(line).trim().to_string();
    let url_regex = Regex::new(r#"https://[^\s)<>"']+"#).expect("url regex");
    let code_regex =
        Regex::new(r"(?i)(?:code|код)[:\s]+([A-Z0-9][A-Z0-9-]{2,})").expect("device code regex");
    let lower = clean.to_ascii_lowercase();
    let url = url_regex.find(&clean).map(|found| {
        found
            .as_str()
            .trim_end_matches(['.', ',', ')', ']', '}'])
            .to_string()
    });
    if lower.contains("enter code") || lower.contains("verification") {
        let user_code = code_regex
            .captures(&clean)
            .map(|captures| captures[1].to_string());
        return OAuthEvent {
            provider: provider.to_string(),
            kind: "device_code".into(),
            text: Some(clean),
            url,
            user_code,
            done: false,
            success: false,
            message: None,
        };
    }
    if let Some(url) = url {
        return OAuthEvent {
            provider: provider.to_string(),
            kind: "url".into(),
            text: Some(clean),
            url: Some(url),
            user_code: None,
            done: false,
            success: false,
            message: None,
        };
    }
    OAuthEvent {
        provider: provider.to_string(),
        kind: "output".into(),
        text: Some(clean),
        url: None,
        user_code: None,
        done: false,
        success: false,
        message: None,
    }
}

fn pty_command(binary: &Path) -> CommandBuilder {
    #[cfg(windows)]
    {
        let shim = binary
            .extension()
            .and_then(|extension| extension.to_str())
            .map(|extension| matches!(extension.to_ascii_lowercase().as_str(), "cmd" | "bat"))
            .unwrap_or(false);
        if shim {
            let mut command = CommandBuilder::new("cmd");
            command.arg("/C");
            command.arg(binary.as_os_str());
            return command;
        }
    }
    CommandBuilder::new(binary.as_os_str())
}

fn private_dir(config_dir: &Path, provider: &str) -> PathBuf {
    config_dir
        .join("runtime")
        .join("oauth")
        .join(format!("{provider}-{}", uuid::Uuid::new_v4()))
}

fn emit(app: &AppHandle, event: OAuthEvent) {
    let _ = app.emit(OAUTH_EVENT, event);
}

/// Starts one login. The command returns immediately; the PTY output and the
/// final status arrive on `provider://oauth`.
pub fn start(
    app: &AppHandle,
    config_dir: &Path,
    provider: &str,
    proxy: &crate::models::ProxyConfig,
) -> Result<OAuthEvent, AppError> {
    provider_presets::oauth_preset(provider)
        .ok_or_else(|| AppError::Other(format!("Unknown OAuth provider: {provider}")))?;
    let state = app.state::<crate::AppState>();
    if state.oauth.is_running(provider) {
        return Err(AppError::Other(format!(
            "OAuth login for {provider} is already running"
        )));
    }
    let binary = crate::pi_bridge::resolve_pi_binary().ok_or_else(|| {
        AppError::Other(crate::pi_bridge::missing_pi_detail(
            None,
            None,
            &crate::pi_bridge::probe_agent_dir(config_dir),
        ))
    })?;
    let dir = TempOauthDir::new(private_dir(config_dir, provider));
    std::fs::create_dir_all(dir.path())?;
    let _ = crate::auth_store::copy_managed_to(dir.path(), config_dir);

    let pty_system = native_pty_system();
    let pair = pty_system
        .openpty(PtySize {
            rows: 40,
            cols: 120,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|error| AppError::Other(format!("PTY allocation failed: {error}")))?;
    let command = build_auth_login_command(&binary, config_dir, dir.path(), provider, proxy);
    let mut child = pair
        .slave
        .spawn_command(command)
        .map_err(|error| AppError::Other(format!("OAuth sign-in failed to start: {error}")))?;
    drop(pair.slave);
    let reader = pair
        .master
        .try_clone_reader()
        .map_err(|error| AppError::Other(format!("PTY reader failed: {error}")))?;
    let writer = pair
        .master
        .take_writer()
        .map_err(|error| AppError::Other(format!("PTY writer failed: {error}")))?;
    let killer = child.clone_killer();
    state.oauth.insert(
        provider.to_string(),
        Session {
            writer: Mutex::new(writer),
            killer: Mutex::new(killer),
        },
    );

    let reader_provider = provider.to_string();
    let reader_app = app.clone();
    std::thread::spawn(move || {
        let mut reader = reader;
        let mut buffer = OAuthLineBuffer::default();
        let mut prompts = PromptResponder::default();
        let mut bytes = [0u8; 4096];
        loop {
            match reader.read(&mut bytes) {
                Ok(0) => break,
                Ok(count) => {
                    let text = String::from_utf8_lossy(&bytes[..count]).to_string();
                    let lines = buffer.push(&text);
                    for line in lines {
                        if line.trim().is_empty() {
                            continue;
                        }
                        let event = parse_oauth_line(&reader_provider, &line);
                        if event.kind != "output" || !line.trim().is_empty() {
                            emit(&reader_app, event);
                        }
                        // pi asks for a method number or an enterprise domain
                        // before it can print a code. The UI has a paste field,
                        // but these two prompts must not stall the flow.
                        if let Some(answer) = prompts.observe(&line) {
                            write_prompt_answer(&reader_app, &reader_provider, answer);
                        }
                    }
                    // The same prompts are often written without a trailing
                    // newline; inspect the current tail so login cannot hang.
                    if let Some(answer) = prompts.observe(buffer.pending()) {
                        write_prompt_answer(&reader_app, &reader_provider, answer);
                    }
                }
                Err(_) => break,
            }
        }
    });

    let app = app.clone();
    let config_dir = config_dir.to_path_buf();
    let db = state.db.clone();
    let manager = app.state::<crate::AppState>().oauth.clone();
    let task_provider = provider.to_string();
    let provider_for_task = task_provider.clone();
    let dir = dir.into_path();
    tauri::async_runtime::spawn(async move {
        let dir = TempOauthDir::new(dir);
        let status = tokio::task::spawn_blocking(move || child.wait()).await;
        let success = status
            .ok()
            .and_then(Result::ok)
            .map(|status| status.success())
            .unwrap_or(false);
        let message = if success {
            let _guard = crate::auth_store::AUTH_LOCK.lock().unwrap();
            if crate::auth_store::merge_agent_auth_back(dir.path(), &config_dir).is_err() {
                "Signed in, but failed to sync auth.json".to_string()
            } else {
                String::new()
            }
        } else {
            "OAuth sign-in failed".to_string()
        };
        let task_proxy = db.get_proxy_config().unwrap_or_default();
        let check = check_provider_auth(&config_dir, &task_provider, &task_proxy).await;
        let ready = check
            .as_ref()
            .map(|status| status.status == "ready")
            .unwrap_or(false);
        if success && ready {
            match crate::model_catalog::connect_oauth_provider(&db, &config_dir, &task_provider)
                .await
            {
                Ok(connection) => {
                    emit(
                        &app,
                        OAuthEvent::done(
                            &provider_for_task,
                            true,
                            &format!(
                                "Connected: {} ({})",
                                connection.name,
                                connection.models.len()
                            ),
                        ),
                    );
                }
                Err(error) => emit(
                    &app,
                    OAuthEvent::done(
                        &provider_for_task,
                        true,
                        &format!("Signed in, but failed to load model catalog: {error}"),
                    ),
                ),
            }
        } else {
            emit(
                &app,
                OAuthEvent::done(
                    &provider_for_task,
                    false,
                    if message.is_empty() {
                        "Provider did not confirm sign-in"
                    } else {
                        &message
                    },
                ),
            );
        }
        let _ = std::fs::remove_dir_all(dir.path());
        manager.remove(&task_provider);
    });

    Ok(OAuthEvent::status(provider, "Starting OAuth sign-in…"))
}

pub fn cancel(app: &AppHandle, provider: &str) -> Result<(), AppError> {
    let state = app.state::<crate::AppState>();
    let session = state
        .oauth
        .remove(provider)
        .ok_or_else(|| AppError::Other(format!("No OAuth login for {provider}")))?;
    let _ = session.killer.lock().unwrap().kill();
    let _ = session.writer.lock().unwrap().flush();
    emit(app, OAuthEvent::done(provider, false, "Sign-in cancelled"));
    Ok(())
}

pub async fn check_provider_auth(
    config_dir: &Path,
    provider: &str,
    proxy: &crate::models::ProxyConfig,
) -> Result<OAuthStatus, AppError> {
    if provider_presets::oauth_preset(provider).is_none() {
        return Err(AppError::Other(format!(
            "Unknown OAuth provider: {provider}"
        )));
    }
    let dir = TempOauthDir::new(private_dir(config_dir, provider));
    std::fs::create_dir_all(dir.path())?;
    let _ = crate::auth_store::copy_managed_to(dir.path(), config_dir);
    let binary = crate::pi_bridge::resolve_pi_binary().ok_or_else(|| {
        AppError::Other(crate::pi_bridge::missing_pi_detail(
            None,
            None,
            &crate::pi_bridge::probe_agent_dir(config_dir),
        ))
    })?;
    let mut command = build_auth_check_command(&binary, dir.path(), provider, proxy);
    let output = tokio::time::timeout(std::time::Duration::from_secs(30), command.output())
        .await
        .map_err(|_| AppError::Other("OAuth status check timed out".into()))?
        .map_err(|error| AppError::Other(format!("OAuth status check failed: {error}")))?;
    let _guard = crate::auth_store::AUTH_LOCK.lock().unwrap();
    let _ = crate::auth_store::merge_agent_auth_back(dir.path(), config_dir);
    drop(_guard);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let status = parse_auth_check(&stdout, provider);
    Ok(status)
}

pub fn parse_auth_check(stdout: &str, provider: &str) -> OAuthStatus {
    serde_json::from_str::<OAuthStatus>(stdout.trim()).unwrap_or_else(|_| OAuthStatus {
        status: "invalid".into(),
        provider: provider.to_string(),
        auth_type: None,
        reason: Some("invalid_state".into()),
    })
}

pub fn logout(config_dir: &Path, provider: &str) -> Result<(), AppError> {
    if provider_presets::oauth_preset(provider).is_none() {
        return Err(AppError::Other(format!(
            "Unknown OAuth provider: {provider}"
        )));
    }
    let _guard = crate::auth_store::AUTH_LOCK.lock().unwrap();
    crate::auth_store::remove_provider(config_dir, provider)?;
    Ok(())
}

// The command layer needs to write into the live PTY. Keeping this as a method
// on the manager avoids exposing the Session type.
pub fn submit_value(app: &AppHandle, provider: &str, value: &str) -> Result<(), AppError> {
    let state = app.state::<crate::AppState>();
    let sessions = state.oauth.sessions.lock().unwrap();
    let session = sessions
        .get(provider)
        .ok_or_else(|| AppError::Other(format!("No OAuth login for {provider}")))?;
    let mut writer = session.writer.lock().unwrap();
    writer
        .write_all(format!("{}\r", value.trim()).as_bytes())
        .map_err(|error| AppError::Other(format!("PTY write failed: {error}")))?;
    writer
        .flush()
        .map_err(|error| AppError::Other(format!("PTY flush failed: {error}")))?;
    drop(writer);
    drop(sessions);
    emit(
        app,
        OAuthEvent::status(provider, "Response sent, waiting for confirmation…"),
    );
    Ok(())
}

fn build_auth_login_command(
    binary: &Path,
    config_dir: &Path,
    agent_dir: &Path,
    provider: &str,
    proxy: &crate::models::ProxyConfig,
) -> CommandBuilder {
    let mut command = pty_command(binary);
    let (vars, path) = crate::pi_bridge::spawn_env_pairs_with_config(proxy);
    for (key, value) in vars {
        command.env(key, value);
    }
    command.env("PATH", path);
    command.env("PI_CODING_AGENT_DIR", agent_dir);
    command.env_remove("PI_OFFLINE");
    command.arg("auth");
    command.arg("login");
    command.arg(provider);
    command.arg("--no-browser");
    command.cwd(config_dir);
    command
}

fn build_auth_check_command(
    binary: &Path,
    agent_dir: &Path,
    provider: &str,
    proxy: &crate::models::ProxyConfig,
) -> tokio::process::Command {
    let mut command = crate::pi_bridge::pi_command(binary);
    crate::pi_bridge::apply_spawn_env_with_config(&mut command, proxy);
    command
        .env("PI_CODING_AGENT_DIR", agent_dir)
        .env_remove("PI_OFFLINE")
        .arg("auth")
        .arg("check")
        .arg("--provider")
        .arg(provider)
        .arg("--json")
        .stdin(std::process::Stdio::null());
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_auth_url() {
        let event = parse_oauth_line(
            "openai",
            "Open this URL to sign in:\n  https://auth.example.test/authorize?x=1",
        );
        assert_eq!(event.kind, "url");
        assert_eq!(
            event.url.as_deref(),
            Some("https://auth.example.test/authorize?x=1")
        );
    }

    #[test]
    fn parses_device_code_and_strips_ansi() {
        let event = parse_oauth_line(
            "github-copilot",
            "\x1b[36mOpen https://github.com/login/device and enter code: ABCD-1234\x1b[0m\r",
        );
        assert_eq!(event.kind, "device_code");
        assert_eq!(event.user_code.as_deref(), Some("ABCD-1234"));
        assert_eq!(
            event.url.as_deref(),
            Some("https://github.com/login/device")
        );
    }

    #[test]
    fn buffers_split_lines_until_a_newline() {
        let mut buffer = OAuthLineBuffer::default();
        assert!(buffer.push("Open this URL").is_empty());
        let lines = buffer.push(" to sign in: https://example.test/auth\r\n");
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("https://example.test/auth"));
    }

    #[test]
    fn answers_a_prompt_without_a_newline_only_once() {
        let mut buffer = OAuthLineBuffer::default();
        let mut prompts = PromptResponder::default();
        assert!(buffer.push("Select 1-2: ").is_empty());
        assert_eq!(prompts.observe(buffer.pending()), Some("1"));
        assert_eq!(
            prompts.observe(buffer.pending()),
            None,
            "the same pending prompt must not be answered twice"
        );
        let lines = buffer.push("noise\n");
        assert_eq!(lines.len(), 1);
        assert_eq!(prompts.observe(buffer.pending()), None);
        assert!(buffer.push("Select 1-3: ").is_empty());
        assert_eq!(
            prompts.observe(buffer.pending()),
            Some("1"),
            "a later prompt after ordinary output is answered again"
        );
    }

    #[test]
    fn answers_an_enterprise_domain_prompt_without_a_newline() {
        let mut buffer = OAuthLineBuffer::default();
        let mut prompts = PromptResponder::default();
        assert!(buffer
            .push("Enter GitHub Enterprise domain (leave blank): ")
            .is_empty());
        assert_eq!(prompts.observe(buffer.pending()), Some(""));
        assert_eq!(prompts.observe(buffer.pending()), None);
    }

    #[test]
    fn temp_oauth_dir_removes_on_drop() {
        let path = std::env::temp_dir().join(format!("gh-oauth-temp-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(path.join("nested")).expect("temp dir");
        std::fs::write(path.join("nested").join("auth.json"), "{}").expect("auth file");
        {
            let _guard = TempOauthDir::new(path.clone());
            assert!(path.is_dir());
        }
        assert!(!path.exists(), "the temp dir must not survive the guard");
    }

    #[test]
    fn unknown_text_stays_an_output_event() {
        let event = parse_oauth_line("xai", "Waiting for authentication...");
        assert_eq!(event.kind, "output");
        assert!(event.url.is_none());
    }

    #[test]
    fn parses_check_json_including_not_ready() {
        let ready = parse_auth_check(
            r#"{"status":"ready","provider":"openai","authType":"oauth"}"#,
            "openai",
        );
        assert_eq!(ready.status, "ready");
        assert_eq!(ready.auth_type.as_deref(), Some("oauth"));
        let missing = parse_auth_check(
            r#"{"status":"not_ready","provider":"openai","reason":"credentials_not_configured"}"#,
            "openai",
        );
        assert_eq!(missing.status, "not_ready");
        assert_eq!(
            missing.reason.as_deref(),
            Some("credentials_not_configured")
        );
        let broken = parse_auth_check("not json", "openai");
        assert_eq!(broken.status, "invalid");
    }

    #[test]
    fn oauth_commands_pin_the_private_agent_dir() {
        let binary = PathBuf::from("pi");
        let config_dir = std::env::temp_dir().join("gh-oauth-cfg");
        let agent_dir = std::env::temp_dir().join("gh-oauth-agent");

        let default_proxy = crate::models::ProxyConfig::default();
        let login = build_auth_login_command(
            &binary,
            &config_dir,
            &agent_dir,
            "openai-codex",
            &default_proxy,
        );
        assert_eq!(
            login.get_env("PI_CODING_AGENT_DIR"),
            Some(agent_dir.as_os_str())
        );
        assert_eq!(
            login.get_cwd().map(|p| p.as_os_str()),
            Some(config_dir.as_os_str())
        );

        let check = build_auth_check_command(&binary, &agent_dir, "openai-codex", &default_proxy);
        let check_std = check.as_std();
        let agent_env = check_std
            .get_envs()
            .find(|(k, _)| *k == "PI_CODING_AGENT_DIR")
            .and_then(|(_, v)| v);
        assert_eq!(agent_env, Some(agent_dir.as_os_str()));
        let args: Vec<&std::ffi::OsStr> = check_std.get_args().collect();
        assert!(args.contains(&std::ffi::OsStr::new("auth")));
        assert!(args.contains(&std::ffi::OsStr::new("check")));
        assert!(args.contains(&std::ffi::OsStr::new("openai-codex")));
    }
}

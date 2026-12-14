use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::{SecondsFormat, Utc};
use rusqlite::{params, Connection, OptionalExtension, Row};

use crate::error::AppError;
use crate::masking::MaskingPolicy;
use crate::models::*;
use crate::security;

/// The `app_settings` key a session without a project falls back to.
pub const MASKING_SETTING: &str = "masking_json";

/// The `app_settings` key guarding the one-time hermetic isolation migration.
pub const HERMETIC_MIGRATION_KEY: &str = "hermetic_isolation_v1";

/// The `app_settings` key holding the globally enabled skill IDs as a JSON array.
pub const GLOBAL_ENABLED_SKILL_IDS_KEY: &str = "global_enabled_skill_ids";

/// The `app_settings` key holding the global rules Markdown.
pub const GLOBAL_RULES_MARKDOWN_KEY: &str = "global_rules_markdown";

/// The `app_settings` key holding the global UI scale (`1.0` = 100 %).
pub const UI_SCALE_SETTING: &str = "ui_scale";

/// The `app_settings` key holding the UI language (`"en"` or `"ru"`).
pub const UI_LOCALE_SETTING: &str = "ui_locale";

/// The `app_settings` key holding corporate proxy and custom CA bundle config.
pub const PROXY_CONFIG_SETTING: &str = "proxy_config_json";

/// The `app_settings` key controlling native desktop notifications (`"1"` / `"0"`).
pub const DESKTOP_NOTIFICATIONS_SETTING: &str = "desktop_notifications";

/// The `app_settings` key holding optional monthly spending alert budget in USD.
pub const MONTHLY_BUDGET_SETTING: &str = "monthly_budget_usd";

/// Validates a requested UI locale (`"en"` or `"ru"`).
fn validate_ui_locale(locale: &str) -> Result<String, AppError> {
    match locale.trim() {
        "en" => Ok("en".to_string()),
        "ru" => Ok("ru".to_string()),
        other => Err(AppError::Other(format!(
            "ui_locale must be 'en' or 'ru', got '{other}'"
        ))),
    }
}

fn validate_proxy_url(label: &str, raw: &str) -> Result<String, AppError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("socks5://")
        || lower.starts_with("socks5h://"))
    {
        return Err(AppError::Other(format!(
            "{label} must start with http://, https://, or socks5://"
        )));
    }
    url::Url::parse(trimmed)
        .map_err(|err| AppError::Other(format!("{label} is invalid: {err}")))?;
    Ok(trimmed.to_string())
}

fn validate_ca_bundle_path(raw: &str) -> Result<String, AppError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let path = Path::new(trimmed);
    if !path.is_file() {
        return Err(AppError::Other(format!(
            "CA bundle file does not exist: {trimmed}"
        )));
    }
    Ok(trimmed.to_string())
}

/// Supported UI scale range and step, mirrored by the frontend.
pub const UI_SCALE_MIN: f64 = 0.85;
pub const UI_SCALE_MAX: f64 = 1.35;
pub const UI_SCALE_STEP: f64 = 0.05;

/// Validates a requested UI scale and returns it quantized to the 0.05 step.
///
/// Out-of-range and between-step values are errors instead of being silently
/// clamped: the setter returns the stored value, so the UI must never show a
/// percentage the database does not hold.
fn quantize_ui_scale(scale: f64) -> Result<f64, AppError> {
    if !scale.is_finite() {
        return Err(AppError::Other("ui_scale must be a finite number".into()));
    }
    if !(UI_SCALE_MIN..=UI_SCALE_MAX).contains(&scale) {
        return Err(AppError::Other(format!(
            "ui_scale must be between {UI_SCALE_MIN:.2} and {UI_SCALE_MAX:.2}"
        )));
    }
    let steps = (scale / UI_SCALE_STEP).round();
    if (scale - steps * UI_SCALE_STEP).abs() > 1e-9 {
        return Err(AppError::Other(
            "ui_scale must be a multiple of 0.05".into(),
        ));
    }
    Ok((steps * UI_SCALE_STEP * 100.0).round() / 100.0)
}

/// Parses a stored masking policy without accepting a typo as a default.
///
/// `MaskingPolicy` carries `#[serde(default)]` and, as declared in `masking.rs`,
/// no `#[serde(deny_unknown_fields)]`: serde would silently drop an unknown key
/// and leave that category at its built-in value. For a security setting that is
/// the wrong failure mode (`{"personalID":true}` would quietly disable nothing
/// and enable nothing), so an unknown key is an error at this boundary.
///
/// The known keys are read back from serde through the serialized defaults, not
/// repeated here, so this gate cannot drift when a category is added or renamed.
fn parse_masking_policy(raw: &str) -> Result<MaskingPolicy, AppError> {
    let invalid = |error: serde_json::Error| {
        AppError::Other(format!("project masking policy is invalid: {error}"))
    };
    let value: serde_json::Value = serde_json::from_str(raw).map_err(invalid)?;
    let known: Vec<String> = serde_json::to_value(MaskingPolicy::default())
        .ok()
        .and_then(|value| {
            value
                .as_object()
                .map(|object| object.keys().cloned().collect())
        })
        .unwrap_or_default();
    if let Some(object) = value.as_object() {
        if let Some(unknown) = object.keys().find(|key| !known.contains(key)) {
            return Err(AppError::Other(format!(
                "project masking policy is invalid: unknown field `{unknown}` (expected {})",
                known.join(", ")
            )));
        }
    }
    serde_json::from_value(value).map_err(invalid)
}

pub fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// Everything a finished turn persists on its assistant row. `content` is the
/// final answer; the intermediate segments live in `timeline`.
pub struct MessageWrite<'a> {
    pub content: &'a str,
    pub thinking: Option<&'a str>,
    pub status: &'a str,
    pub timeline: &'a [TimelineSegment],
}

pub struct Db {
    conn: Mutex<Connection>,
    /// G Harness' own configuration directory: the parent of `g-harness.db`.
    ///
    /// Skills, prompts, and per-project stores live below this path. Owning it
    /// on the handle means every read takes the same directory instead of
    /// re-deriving home or environment fallbacks at each call site.
    config_dir: PathBuf,
    cipher: crate::secret_store::SecretCipher,
}

pub struct NewSession<'a> {
    pub title: &'a str,
    pub connection_id: &'a str,
    pub model_id: &'a str,
    pub thinking_level: &'a str,
    pub execution_mode: &'a str,
    pub mcp_ids: &'a [String],
    pub project_id: Option<&'a str>,
}

impl Db {
    pub fn open(path: &Path) -> Result<Self, AppError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let config_dir = path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        let cipher = crate::secret_store::SecretCipher::for_config_dir(&config_dir)?;
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let db = Self {
            conn: Mutex::new(conn),
            config_dir,
            cipher,
        };
        db.init()?;
        db.seed()?;
        db.run_hermetic_isolation_v1()?;
        db.migrate_encrypt_secrets()?;
        Ok(db)
    }

    /// Lightweight connection for auxiliary MCP worker processes (`--mcp-office`).
    /// Never runs startup migrations or marks active streaming turns as interrupted.
    pub fn open_worker(path: &Path) -> Result<Self, AppError> {
        let config_dir = path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        let cipher = crate::secret_store::SecretCipher::for_config_dir(&config_dir)?;
        let conn = Connection::open(path)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        Ok(Self {
            conn: Mutex::new(conn),
            config_dir,
            cipher,
        })
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self, AppError> {
        let conn = Connection::open_in_memory()?;
        let db = Self {
            conn: Mutex::new(conn),
            config_dir: std::env::temp_dir()
                .join(format!("g-harness-mem-{}", uuid::Uuid::new_v4())),
            cipher: crate::secret_store::SecretCipher::ephemeral(),
        };
        db.init()?;
        db.seed()?;
        db.run_hermetic_isolation_v1()?;
        Ok(db)
    }

    pub fn encryption_backend(&self) -> &'static str {
        self.cipher.backend().as_str()
    }

    pub fn get_proxy_config(&self) -> Result<ProxyConfig, AppError> {
        let Some(raw) = self.get_setting(PROXY_CONFIG_SETTING)? else {
            return Ok(ProxyConfig::default());
        };
        if raw.trim().is_empty() {
            return Ok(ProxyConfig::default());
        }
        serde_json::from_str(&raw)
            .map_err(|err| AppError::Other(format!("Stored proxy config is invalid JSON: {err}")))
    }

    pub fn set_proxy_config(&self, input: &ProxyConfig) -> Result<ProxyConfig, AppError> {
        let clean = ProxyConfig {
            http_proxy: validate_proxy_url("HTTP proxy", &input.http_proxy)?,
            https_proxy: validate_proxy_url("HTTPS proxy", &input.https_proxy)?,
            no_proxy: input.no_proxy.trim().to_string(),
            ca_bundle_path: validate_ca_bundle_path(&input.ca_bundle_path)?,
        };
        let encoded = serde_json::to_string(&clean)?;
        self.set_setting(PROXY_CONFIG_SETTING, &encoded)?;
        Ok(clean)
    }

    pub fn get_desktop_notifications(&self) -> Result<bool, AppError> {
        Ok(self.get_setting(DESKTOP_NOTIFICATIONS_SETTING)?.as_deref() == Some("1"))
    }

    pub fn set_desktop_notifications(&self, enabled: bool) -> Result<bool, AppError> {
        self.set_setting(
            DESKTOP_NOTIFICATIONS_SETTING,
            if enabled { "1" } else { "0" },
        )?;
        Ok(enabled)
    }

    pub fn get_monthly_budget(&self) -> Result<Option<f64>, AppError> {
        let Some(raw) = self.get_setting(MONTHLY_BUDGET_SETTING)? else {
            return Ok(None);
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        let val: f64 = trimmed
            .parse()
            .map_err(|_| AppError::Other("Stored monthly budget is not a valid number".into()))?;
        if !val.is_finite() || val < 0.0 {
            return Ok(None);
        }
        Ok(Some(val))
    }

    pub fn set_monthly_budget(&self, budget: Option<f64>) -> Result<Option<f64>, AppError> {
        match budget {
            None => {
                self.set_setting(MONTHLY_BUDGET_SETTING, "")?;
                Ok(None)
            }
            Some(val) => {
                if !val.is_finite() || val <= 0.0 {
                    return Err(AppError::Other(
                        "Monthly budget must be a positive number".into(),
                    ));
                }
                let rounded = (val * 100.0).round() / 100.0;
                self.set_setting(MONTHLY_BUDGET_SETTING, &rounded.to_string())?;
                Ok(Some(rounded))
            }
        }
    }

    pub fn usage_analytics(&self) -> Result<UsageAnalytics, AppError> {
        let monthly_budget_usd = self.get_monthly_budget()?;
        let conn = self.conn.lock().unwrap();
        let (total_tokens, total_cost): (i64, f64) = conn.query_row(
            "SELECT COALESCE(SUM(total_tokens), 0), COALESCE(SUM(COALESCE(total_cost, 0.0)), 0.0)
             FROM session_usage",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;

        let mut model_stmt = conn.prepare(
            "SELECT CASE WHEN TRIM(s.model_id) = '' THEN 'unknown' ELSE s.model_id END AS model_id,
                    COALESCE(SUM(u.total_tokens), 0) AS total_tokens,
                    COALESCE(SUM(COALESCE(u.total_cost, 0.0)), 0.0) AS total_cost,
                    COUNT(*) AS session_count
             FROM session_usage u
             JOIN sessions s ON s.id = u.session_id
             GROUP BY model_id
             ORDER BY total_tokens DESC",
        )?;
        let by_model = model_stmt
            .query_map([], |row| {
                Ok(ModelUsageRow {
                    model_id: row.get("model_id")?,
                    total_tokens: row.get("total_tokens")?,
                    total_cost: row.get("total_cost")?,
                    session_count: row.get("session_count")?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let mut proj_stmt = conn.prepare(
            "SELECT s.project_id AS project_id,
                    COALESCE(p.name, '') AS project_name,
                    COALESCE(SUM(u.total_tokens), 0) AS total_tokens,
                    COALESCE(SUM(COALESCE(u.total_cost, 0.0)), 0.0) AS total_cost,
                    COUNT(*) AS session_count
             FROM session_usage u
             JOIN sessions s ON s.id = u.session_id
             LEFT JOIN projects p ON p.id = s.project_id
             GROUP BY s.project_id
             ORDER BY total_tokens DESC",
        )?;
        let by_project = proj_stmt
            .query_map([], |row| {
                Ok(ProjectUsageRow {
                    project_id: row.get("project_id")?,
                    project_name: row.get("project_name")?,
                    total_tokens: row.get("total_tokens")?,
                    total_cost: row.get("total_cost")?,
                    session_count: row.get("session_count")?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        Ok(UsageAnalytics {
            total_tokens,
            total_cost,
            monthly_budget_usd,
            by_model,
            by_project,
        })
    }

    fn migrate_encrypt_secrets(&self) -> Result<(), AppError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;

        let keys: Vec<(String, String)> = {
            let mut stmt = tx.prepare(
                "SELECT id, api_key FROM model_connections
                 WHERE api_key != '' AND api_key NOT LIKE 'enc:v1:%'",
            )?;
            let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        for (id, plain) in keys {
            let encrypted = self.cipher.encrypt(&plain)?;
            tx.execute(
                "UPDATE model_connections SET api_key = ?1 WHERE id = ?2",
                params![encrypted, id],
            )?;
        }

        let vault_rows: Vec<(String, String, String)> = {
            let mut stmt = tx.prepare(
                "SELECT session_id, token, original FROM session_vault
                 WHERE original != '' AND original NOT LIKE 'enc:v1:%'",
            )?;
            let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        for (session_id, token, plain) in vault_rows {
            let encrypted = self.cipher.encrypt(&plain)?;
            tx.execute(
                "UPDATE session_vault SET original = ?1 WHERE session_id = ?2 AND token = ?3",
                params![encrypted, session_id, token],
            )?;
        }

        tx.commit()?;
        Ok(())
    }

    pub fn config_dir(&self) -> &Path {
        &self.config_dir
    }

    fn init(&self) -> Result<(), AppError> {
        let conn = self.conn.lock().unwrap();
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS sessions (
                id          TEXT PRIMARY KEY,
                title       TEXT NOT NULL,
                model_id    TEXT NOT NULL,
                connection_id TEXT NOT NULL DEFAULT '',
                thinking_level TEXT NOT NULL DEFAULT 'medium',
                execution_mode TEXT NOT NULL DEFAULT 'smart',
                pinned      INTEGER NOT NULL DEFAULT 0,
                preview     TEXT NOT NULL DEFAULT '',
                mcp_ids     TEXT NOT NULL DEFAULT '[]',
                goal        TEXT,
                pi_session_path TEXT,
                pi_leaf_id  TEXT,
                first_kept_entry_id TEXT,
                created_at  TEXT NOT NULL,
                updated_at  TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS messages (
                id          TEXT PRIMARY KEY,
                session_id  TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                role        TEXT NOT NULL,
                content     TEXT NOT NULL DEFAULT '',
                thinking    TEXT,
                attachments TEXT NOT NULL DEFAULT '[]',
                timeline_json TEXT NOT NULL DEFAULT '[]',
                steps_json  TEXT NOT NULL DEFAULT '[]',
                status      TEXT NOT NULL DEFAULT 'done',
                created_at  TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS applied_proposals (
                message_id  TEXT PRIMARY KEY,
                session_id  TEXT NOT NULL,
                report_json TEXT NOT NULL,
                applied_at  TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS tool_calls (
                id          TEXT PRIMARY KEY,
                message_id  TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
                session_id  TEXT NOT NULL,
                server_id   TEXT NOT NULL,
                server_name TEXT NOT NULL,
                tool_name   TEXT NOT NULL,
                args        TEXT NOT NULL DEFAULT '{}',
                result      TEXT,
                status      TEXT NOT NULL DEFAULT 'running',
                duration_ms INTEGER,
                created_at  TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS prompt_templates (
                id          TEXT PRIMARY KEY,
                title       TEXT NOT NULL,
                description TEXT NOT NULL,
                prompt      TEXT NOT NULL,
                category    TEXT NOT NULL,
                mcp_ids     TEXT NOT NULL DEFAULT '[]',
                icon        TEXT NOT NULL DEFAULT 'sparkles',
                builtin     INTEGER NOT NULL DEFAULT 1,
                created_at  TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS mcp_configs (
                id              TEXT PRIMARY KEY,
                name            TEXT NOT NULL,
                short_name      TEXT NOT NULL,
                description     TEXT NOT NULL,
                transport       TEXT NOT NULL,
                endpoint        TEXT NOT NULL,
                exposure        TEXT NOT NULL DEFAULT 'direct',
                tools           TEXT NOT NULL DEFAULT '[]',
                command         TEXT,
                args            TEXT NOT NULL DEFAULT '[]',
                headers         TEXT NOT NULL DEFAULT '{}',
                env             TEXT NOT NULL DEFAULT '{}',
                enabled         INTEGER NOT NULL DEFAULT 1,
                requires_key    INTEGER NOT NULL DEFAULT 0,
                status          TEXT NOT NULL DEFAULT 'unknown',
                status_detail   TEXT,
                latency_ms      INTEGER,
                last_checked_at TEXT
            );

            CREATE TABLE IF NOT EXISTS app_settings (
                key   TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS model_connections (
                id         TEXT PRIMARY KEY,
                name       TEXT NOT NULL,
                provider   TEXT NOT NULL,
                protocol   TEXT NOT NULL,
                base_url   TEXT NOT NULL,
                api_key    TEXT NOT NULL DEFAULT '',
                models_json TEXT NOT NULL DEFAULT '[]',
                default_model_id TEXT,
                context_window INTEGER,
                model_metadata_json TEXT NOT NULL DEFAULT '{}',
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS session_usage (
                session_id               TEXT PRIMARY KEY REFERENCES sessions(id) ON DELETE CASCADE,
                input_tokens             INTEGER NOT NULL DEFAULT 0,
                output_tokens            INTEGER NOT NULL DEFAULT 0,
                cache_read_tokens        INTEGER NOT NULL DEFAULT 0,
                cache_write_tokens       INTEGER NOT NULL DEFAULT 0,
                total_tokens             INTEGER NOT NULL DEFAULT 0,
                total_cost               REAL,
                context_window           INTEGER,
                compaction_reserve_tokens INTEGER NOT NULL DEFAULT 16384,
                last_context_tokens      INTEGER,
                system_prompt_tokens     INTEGER NOT NULL DEFAULT 0,
                skills_tokens            INTEGER NOT NULL DEFAULT 0,
                tools_tokens             INTEGER NOT NULL DEFAULT 0,
                updated_at               TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS session_vault (
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                token      TEXT NOT NULL,
                original   TEXT NOT NULL,
                category   TEXT NOT NULL,
                source     TEXT NOT NULL,
                created_at TEXT NOT NULL,
                PRIMARY KEY (session_id, token),
                UNIQUE (session_id, original)
            );

            CREATE TABLE IF NOT EXISTS projects (
                id                          TEXT PRIMARY KEY,
                name                        TEXT NOT NULL,
                description                 TEXT NOT NULL DEFAULT '',
                folders                     TEXT NOT NULL DEFAULT '[]',
                mcp_ids                     TEXT NOT NULL DEFAULT '[]',
                enabled_skill_ids           TEXT NOT NULL DEFAULT '[]',
                rules_markdown              TEXT NOT NULL DEFAULT '',
                rules_token_budget          INTEGER NOT NULL DEFAULT 20000,
                customizations_token_budget INTEGER NOT NULL DEFAULT 20000,
                masking_json                TEXT NOT NULL DEFAULT '{}',
                inherit_global_rules        INTEGER NOT NULL DEFAULT 1,
                disabled_rule_files         TEXT NOT NULL DEFAULT '[]',
                default_connection_id       TEXT,
                default_model_id            TEXT,
                default_thinking_level      TEXT,
                default_execution_mode      TEXT,
                builtin_overrides_json      TEXT NOT NULL DEFAULT '{}',
                sort_order                  INTEGER NOT NULL DEFAULT 0,
                created_at                  TEXT NOT NULL,
                updated_at                  TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS audit_log (
                id         TEXT PRIMARY KEY,
                session_id TEXT,
                project_id TEXT,
                kind       TEXT NOT NULL,
                payload    TEXT NOT NULL DEFAULT '',
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS side_questions (
                id         TEXT PRIMARY KEY,
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                question   TEXT NOT NULL,
                answer     TEXT NOT NULL DEFAULT '',
                model_id   TEXT NOT NULL DEFAULT '',
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS turn_checkpoints (
                id          TEXT PRIMARY KEY,
                session_id  TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                message_id  TEXT NOT NULL,
                files_json  TEXT NOT NULL DEFAULT '[]',
                created_at  TEXT NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_messages_session ON messages(session_id, created_at);
            CREATE INDEX IF NOT EXISTS idx_tool_calls_message ON tool_calls(message_id);
            CREATE INDEX IF NOT EXISTS idx_sessions_updated ON sessions(pinned DESC, updated_at DESC);
            CREATE INDEX IF NOT EXISTS idx_audit_created ON audit_log(created_at DESC);
            CREATE INDEX IF NOT EXISTS idx_turn_checkpoints_session ON turn_checkpoints(session_id, created_at DESC);
            CREATE INDEX IF NOT EXISTS idx_side_questions_session ON side_questions(session_id, created_at);
            "#,
        )?;

        // Idempotent migrations: SQLite has no ADD COLUMN IF NOT EXISTS.
        if !column_exists(&conn, "sessions", "project_id") {
            conn.execute(
                "ALTER TABLE sessions ADD COLUMN project_id TEXT REFERENCES projects(id) ON DELETE SET NULL",
                [],
            )?;
        }
        if !column_exists(&conn, "sessions", "goal") {
            conn.execute("ALTER TABLE sessions ADD COLUMN goal TEXT", [])?;
        }
        if !column_exists(&conn, "sessions", "connection_id") {
            conn.execute(
                "ALTER TABLE sessions ADD COLUMN connection_id TEXT NOT NULL DEFAULT ''",
                [],
            )?;
        }
        if !column_exists(&conn, "sessions", "thinking_level") {
            conn.execute(
                "ALTER TABLE sessions ADD COLUMN thinking_level TEXT NOT NULL DEFAULT 'medium'",
                [],
            )?;
        }
        if !column_exists(&conn, "sessions", "execution_mode") {
            conn.execute(
                "ALTER TABLE sessions ADD COLUMN execution_mode TEXT NOT NULL DEFAULT 'smart'",
                [],
            )?;
        }
        if !column_exists(&conn, "sessions", "pi_session_path") {
            conn.execute("ALTER TABLE sessions ADD COLUMN pi_session_path TEXT", [])?;
        }
        if !column_exists(&conn, "sessions", "pi_leaf_id") {
            conn.execute("ALTER TABLE sessions ADD COLUMN pi_leaf_id TEXT", [])?;
        }
        if !column_exists(&conn, "sessions", "first_kept_entry_id") {
            conn.execute(
                "ALTER TABLE sessions ADD COLUMN first_kept_entry_id TEXT",
                [],
            )?;
        }
        if !column_exists(&conn, "projects", "masking_json") {
            conn.execute(
                "ALTER TABLE projects ADD COLUMN masking_json TEXT NOT NULL DEFAULT '{}'",
                [],
            )?;
        }
        if !column_exists(&conn, "projects", "inherit_global_rules") {
            conn.execute(
                "ALTER TABLE projects ADD COLUMN inherit_global_rules INTEGER NOT NULL DEFAULT 1",
                [],
            )?;
        }
        if !column_exists(&conn, "projects", "disabled_rule_files") {
            conn.execute(
                "ALTER TABLE projects ADD COLUMN disabled_rule_files TEXT NOT NULL DEFAULT '[]'",
                [],
            )?;
        }
        if !column_exists(&conn, "projects", "default_connection_id") {
            conn.execute(
                "ALTER TABLE projects ADD COLUMN default_connection_id TEXT",
                [],
            )?;
        }
        if !column_exists(&conn, "projects", "default_model_id") {
            conn.execute("ALTER TABLE projects ADD COLUMN default_model_id TEXT", [])?;
        }
        if !column_exists(&conn, "projects", "default_thinking_level") {
            conn.execute(
                "ALTER TABLE projects ADD COLUMN default_thinking_level TEXT",
                [],
            )?;
        }
        if !column_exists(&conn, "projects", "default_execution_mode") {
            conn.execute(
                "ALTER TABLE projects ADD COLUMN default_execution_mode TEXT",
                [],
            )?;
        }
        if !column_exists(&conn, "projects", "builtin_overrides_json") {
            conn.execute(
                "ALTER TABLE projects ADD COLUMN builtin_overrides_json TEXT NOT NULL DEFAULT '{}'",
                [],
            )?;
        }
        if !column_exists(&conn, "model_connections", "models_json") {
            conn.execute(
                "ALTER TABLE model_connections ADD COLUMN models_json TEXT NOT NULL DEFAULT '[]'",
                [],
            )?;
        }
        if !column_exists(&conn, "model_connections", "default_model_id") {
            conn.execute(
                "ALTER TABLE model_connections ADD COLUMN default_model_id TEXT",
                [],
            )?;
        }
        if !column_exists(&conn, "model_connections", "context_window") {
            conn.execute(
                "ALTER TABLE model_connections ADD COLUMN context_window INTEGER",
                [],
            )?;
        }
        if !column_exists(&conn, "model_connections", "model_metadata_json") {
            conn.execute(
                "ALTER TABLE model_connections ADD COLUMN model_metadata_json TEXT NOT NULL DEFAULT '{}'",
                [],
            )?;
        }
        // Legacy rows stored the connection id in sessions.model_id and one model in model_connections.model_id.
        conn.execute(
            "UPDATE sessions SET connection_id = model_id WHERE connection_id = ''",
            [],
        )?;
        if column_exists(&conn, "model_connections", "model_id") {
            conn.execute_batch(
                "CREATE TABLE model_connections_migrated (
                     id               TEXT PRIMARY KEY,
                     name             TEXT NOT NULL,
                     provider         TEXT NOT NULL,
                     protocol         TEXT NOT NULL,
                     base_url         TEXT NOT NULL,
                     api_key          TEXT NOT NULL DEFAULT '',
                     models_json      TEXT NOT NULL DEFAULT '[]',
                     default_model_id TEXT,
                     context_window   INTEGER,
                     model_metadata_json TEXT NOT NULL DEFAULT '{}',
                     created_at       TEXT NOT NULL,
                     updated_at       TEXT NOT NULL
                 );
                 INSERT INTO model_connections_migrated
                     (id, name, provider, protocol, base_url, api_key, models_json, default_model_id, created_at, updated_at)
                 SELECT id, name, provider, protocol, base_url, api_key,
                     CASE WHEN models_json = '[]' AND model_id <> '' THEN json_array(model_id) ELSE models_json END,
                     COALESCE(default_model_id, NULLIF(model_id, '')),
                     created_at, updated_at
                 FROM model_connections;
                 DROP TABLE model_connections;
                 ALTER TABLE model_connections_migrated RENAME TO model_connections;",
            )?;
        }
        conn.execute(
            "UPDATE sessions SET model_id = COALESCE(
                (SELECT mc.default_model_id FROM model_connections mc WHERE mc.id = sessions.connection_id),
                model_id)
             WHERE model_id = connection_id",
            [],
        )?;
        if !column_exists(&conn, "mcp_configs", "badge") {
            conn.execute("ALTER TABLE mcp_configs ADD COLUMN badge TEXT", [])?;
        }
        if !column_exists(&conn, "mcp_configs", "category") {
            conn.execute("ALTER TABLE mcp_configs ADD COLUMN category TEXT", [])?;
        }
        if !column_exists(&conn, "mcp_configs", "headers") {
            conn.execute(
                "ALTER TABLE mcp_configs ADD COLUMN headers TEXT NOT NULL DEFAULT '{}'",
                [],
            )?;
        }
        if !column_exists(&conn, "mcp_configs", "env") {
            conn.execute(
                "ALTER TABLE mcp_configs ADD COLUMN env TEXT NOT NULL DEFAULT '{}'",
                [],
            )?;
        }
        if !column_exists(&conn, "mcp_configs", "command") {
            conn.execute("ALTER TABLE mcp_configs ADD COLUMN command TEXT", [])?;
        }
        if !column_exists(&conn, "mcp_configs", "args") {
            conn.execute(
                "ALTER TABLE mcp_configs ADD COLUMN args TEXT NOT NULL DEFAULT '[]'",
                [],
            )?;
        }
        if !column_exists(&conn, "mcp_configs", "exposure") {
            conn.execute(
                "ALTER TABLE mcp_configs ADD COLUMN exposure TEXT NOT NULL DEFAULT 'direct'",
                [],
            )?;
        }
        if !column_exists(&conn, "messages", "timeline_json") {
            conn.execute(
                "ALTER TABLE messages ADD COLUMN timeline_json TEXT NOT NULL DEFAULT '[]'",
                [],
            )?;
        }
        if !column_exists(&conn, "messages", "steps_json") {
            conn.execute(
                "ALTER TABLE messages ADD COLUMN steps_json TEXT NOT NULL DEFAULT '[]'",
                [],
            )?;
        }
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_sessions_project ON sessions(project_id, updated_at DESC)",
            [],
        )?;
        conn.execute_batch(
            r#"
            CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
                message_id UNINDEXED,
                session_id UNINDEXED,
                role UNINDEXED,
                content,
                tokenize = 'unicode61 remove_diacritics 2'
            );

            CREATE TRIGGER IF NOT EXISTS trg_messages_fts_ai AFTER INSERT ON messages BEGIN
                INSERT INTO messages_fts(message_id, session_id, role, content)
                VALUES (NEW.id, NEW.session_id, NEW.role, NEW.content);
            END;

            CREATE TRIGGER IF NOT EXISTS trg_messages_fts_ad AFTER DELETE ON messages BEGIN
                DELETE FROM messages_fts WHERE message_id = OLD.id;
            END;

            CREATE TRIGGER IF NOT EXISTS trg_messages_fts_au AFTER UPDATE OF content ON messages BEGIN
                DELETE FROM messages_fts WHERE message_id = OLD.id;
                INSERT INTO messages_fts(message_id, session_id, role, content)
                VALUES (NEW.id, NEW.session_id, NEW.role, NEW.content);
            END;
            "#,
        )?;
        let fts_count: i64 =
            conn.query_row("SELECT COUNT(*) FROM messages_fts", [], |row| row.get(0))?;
        let msg_count: i64 =
            conn.query_row("SELECT COUNT(*) FROM messages", [], |row| row.get(0))?;
        if fts_count == 0 && msg_count > 0 {
            conn.execute(
                "INSERT INTO messages_fts(message_id, session_id, role, content)
                 SELECT id, session_id, role, content FROM messages",
                [],
            )?;
        }
        // A process restart cannot resume an in-flight pi generation, so stale rows must not look active.
        conn.execute(
            "UPDATE messages SET status = 'interrupted' WHERE status = 'streaming'",
            [],
        )?;
        conn.execute(
            "UPDATE tool_calls SET status = 'error' WHERE status = 'running'",
            [],
        )?;
        Ok(())
    }

    fn seed(&self) -> Result<(), AppError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;

        // A fresh database stays empty: the first launch shows the empty state
        // and asks the user to add a model connection.
        tx.execute(
            "INSERT OR IGNORE INTO app_settings (key, value) VALUES ('user_name', 'User')",
            [],
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO app_settings (key, value) VALUES ('user_role', 'Local profile')",
            [],
        )?;

        tx.commit()?;
        Ok(())
    }

    pub fn list_sessions(
        &self,
        query: Option<&str>,
        mcp: Option<&str>,
    ) -> Result<Vec<Session>, AppError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT s.*, (SELECT COUNT(*) FROM messages m WHERE m.session_id = s.id) AS message_count
             FROM sessions s
             ORDER BY s.pinned DESC, s.updated_at DESC",
        )?;
        let rows = stmt.query_map([], row_to_session)?;
        let mut sessions = rows.collect::<Result<Vec<_>, _>>()?;

        if let Some(q) = query.map(str::trim).filter(|q| !q.is_empty()) {
            let q = q.to_lowercase();
            sessions.retain(|s| {
                s.title.to_lowercase().contains(&q) || s.preview.to_lowercase().contains(&q)
            });
        }
        if let Some(m) = mcp {
            sessions.retain(|s| s.mcp_ids.iter().any(|id| id == m));
        }
        Ok(sessions)
    }

    pub fn get_session(&self, id: &str) -> Result<Session, AppError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT s.*, (SELECT COUNT(*) FROM messages m WHERE m.session_id = s.id) AS message_count
             FROM sessions s WHERE s.id = ?1",
            params![id],
            row_to_session,
        )
        .map_err(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => AppError::Other("Session not found".into()),
            other => other.into(),
        })
    }

    pub fn insert_session(&self, session: &NewSession<'_>) -> Result<Session, AppError> {
        let id = format!("ses-{}", uuid::Uuid::new_v4());
        let now = now_iso();
        {
            let conn = self.conn.lock().unwrap();
            conn.execute(
                "INSERT INTO sessions (id, title, connection_id, model_id, thinking_level, execution_mode, pinned, preview, mcp_ids, project_id, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, '', ?7, ?8, ?9, ?9)",
                params![
                    id,
                    session.title,
                    session.connection_id,
                    session.model_id,
                    session.thinking_level,
                    session.execution_mode,
                    serde_json::to_string(session.mcp_ids)?,
                    session.project_id,
                    now
                ],
            )?;
        }
        self.get_session(&id)
    }

    pub fn delete_session(&self, id: &str) -> Result<(), AppError> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM sessions WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn insert_turn_checkpoint(
        &self,
        cp: &crate::checkpoints::TurnCheckpoint,
    ) -> Result<(), AppError> {
        let files_json = serde_json::to_string(&cp.files)?;
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO turn_checkpoints (id, session_id, message_id, files_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                cp.id,
                cp.session_id,
                cp.message_id,
                files_json,
                cp.created_at
            ],
        )?;
        Ok(())
    }

    pub fn list_session_checkpoints(
        &self,
        session_id: &str,
    ) -> Result<Vec<crate::checkpoints::TurnCheckpoint>, AppError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, session_id, message_id, files_json, created_at
             FROM turn_checkpoints
             WHERE session_id = ?1
             ORDER BY created_at DESC, rowid DESC",
        )?;
        let rows = stmt.query_map(params![session_id], |row| {
            let files_json: String = row.get("files_json")?;
            let files: Vec<crate::checkpoints::FileChange> =
                serde_json::from_str(&files_json).unwrap_or_default();
            Ok(crate::checkpoints::TurnCheckpoint {
                id: row.get("id")?,
                session_id: row.get("session_id")?,
                message_id: row.get("message_id")?,
                created_at: row.get("created_at")?,
                files,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn get_turn_checkpoint(
        &self,
        id: &str,
    ) -> Result<crate::checkpoints::TurnCheckpoint, AppError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id, session_id, message_id, files_json, created_at
             FROM turn_checkpoints
             WHERE id = ?1",
            params![id],
            |row| {
                let files_json: String = row.get("files_json")?;
                let files: Vec<crate::checkpoints::FileChange> =
                    serde_json::from_str(&files_json).unwrap_or_default();
                Ok(crate::checkpoints::TurnCheckpoint {
                    id: row.get("id")?,
                    session_id: row.get("session_id")?,
                    message_id: row.get("message_id")?,
                    created_at: row.get("created_at")?,
                    files,
                })
            },
        )
        .map_err(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => AppError::Other("Checkpoint not found".into()),
            other => other.into(),
        })
    }

    pub fn fork_session(
        &self,
        session_id: &str,
        up_to_message_id: &str,
    ) -> Result<Session, AppError> {
        let source = self.get_session(session_id)?;
        let messages = self.messages(session_id)?;
        let idx = messages
            .iter()
            .position(|m| m.id == up_to_message_id)
            .ok_or_else(|| {
                AppError::Other("Target message does not belong to this session".into())
            })?;
        let slice = &messages[..=idx];

        let new_id = format!("ses-{}", uuid::Uuid::new_v4());
        let now = now_iso();
        let branch_title = format!("{} (branch)", source.title);
        let preview = slice
            .last()
            .map(|m| m.content.chars().take(120).collect::<String>())
            .unwrap_or_default();
        let mcp_json = serde_json::to_string(&source.mcp_ids)?;

        {
            let mut conn = self.conn.lock().unwrap();
            let tx = conn.transaction()?;
            tx.execute(
                "INSERT INTO sessions (id, title, connection_id, model_id, thinking_level, execution_mode, pinned, preview, mcp_ids, project_id, goal, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7, ?8, ?9, ?10, ?11, ?11)",
                params![
                    new_id,
                    branch_title,
                    source.connection_id,
                    source.model_id,
                    source.thinking_level,
                    source.execution_mode,
                    preview,
                    mcp_json,
                    source.project_id,
                    source.goal,
                    now
                ],
            )?;
            for msg in slice {
                let new_msg_id = format!("msg-{}", uuid::Uuid::new_v4());
                let attachments_json = serde_json::to_string(&msg.attachments)?;
                let timeline_json = serde_json::to_string(&msg.timeline)?;
                let steps_json = serde_json::to_string(&msg.steps)?;
                tx.execute(
                    "INSERT INTO messages (id, session_id, role, content, thinking, attachments, timeline_json, steps_json, status, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    params![
                        new_msg_id,
                        new_id,
                        msg.role,
                        msg.content,
                        msg.thinking,
                        attachments_json,
                        timeline_json,
                        steps_json,
                        msg.status,
                        msg.created_at
                    ],
                )?;
                for tc in &msg.tool_calls {
                    let new_tc_id = format!("tc-{}", uuid::Uuid::new_v4());
                    let args_json = serde_json::to_string(&tc.args)?;
                    let result_json = tc.result.as_ref().map(serde_json::to_string).transpose()?;
                    tx.execute(
                        "INSERT INTO tool_calls (id, message_id, server_id, server_name, tool_name, args, result, status, duration_ms, created_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                        params![
                            new_tc_id,
                            new_msg_id,
                            tc.server_id,
                            tc.server_name,
                            tc.tool_name,
                            args_json,
                            result_json,
                            tc.status,
                            tc.duration_ms,
                            tc.created_at
                        ],
                    )?;
                }
            }
            tx.commit()?;
        }

        let source_vault = self.list_session_vault(session_id)?;
        if !source_vault.is_empty() {
            let cloned: Vec<crate::models::VaultEntry> = source_vault
                .into_iter()
                .map(|mut entry| {
                    entry.session_id = new_id.clone();
                    entry
                })
                .collect();
            self.insert_vault_entries(&cloned)?;
        }

        self.get_session(&new_id)
    }

    pub fn truncate_session_from_message(
        &self,
        session_id: &str,
        message_id: &str,
    ) -> Result<usize, AppError> {
        let mut conn = self.conn.lock().unwrap();
        let target_rowid: i64 = conn
            .query_row(
                "SELECT rowid FROM messages WHERE session_id = ?1 AND id = ?2",
                params![session_id, message_id],
                |row| row.get(0),
            )
            .map_err(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => {
                    AppError::Other("Message not found in session".into())
                }
                other => other.into(),
            })?;

        let tx = conn.transaction()?;
        let deleted = tx.execute(
            "DELETE FROM messages WHERE session_id = ?1 AND rowid >= ?2",
            params![session_id, target_rowid],
        )?;
        let last_preview: String = tx
            .query_row(
                "SELECT content FROM messages WHERE session_id = ?1 ORDER BY rowid DESC LIMIT 1",
                params![session_id],
                |row| row.get(0),
            )
            .optional()?
            .map(|c: String| c.chars().take(120).collect())
            .unwrap_or_default();
        tx.execute(
            "UPDATE sessions
             SET pi_session_path = NULL,
                 pi_leaf_id = NULL,
                 first_kept_entry_id = NULL,
                 preview = ?2,
                 updated_at = ?3
             WHERE id = ?1",
            params![session_id, last_preview, now_iso()],
        )?;
        tx.commit()?;
        Ok(deleted)
    }

    pub fn set_pinned(&self, id: &str, pinned: bool) -> Result<(), AppError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE sessions SET pinned = ?2 WHERE id = ?1",
            params![id, pinned as i32],
        )?;
        Ok(())
    }

    /// A user-chosen title. Unlike `touch_session`, this is not an auto-title:
    /// an empty name is refused instead of blanking the row, and an unknown id
    /// is an error rather than a silent no-op.
    pub fn set_session_title(&self, id: &str, title: &str) -> Result<(), AppError> {
        let title = title.trim();
        if title.is_empty() {
            return Err(AppError::Other("Session title cannot be empty".into()));
        }
        let conn = self.conn.lock().unwrap();
        let updated = conn.execute(
            "UPDATE sessions SET title = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, title, now_iso()],
        )?;
        if updated == 0 {
            return Err(AppError::Other(format!("Unknown session: {id}")));
        }
        Ok(())
    }

    pub fn set_session_model_selection(
        &self,
        id: &str,
        connection_id: &str,
        model_id: &str,
    ) -> Result<(), AppError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE sessions SET connection_id = ?2, model_id = ?3, updated_at = ?4 WHERE id = ?1",
            params![id, connection_id, model_id, now_iso()],
        )?;
        Ok(())
    }

    pub fn set_session_thinking(&self, id: &str, level: &str) -> Result<(), AppError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE sessions SET thinking_level = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, level, now_iso()],
        )?;
        Ok(())
    }

    pub fn set_session_execution_mode(&self, id: &str, mode: &str) -> Result<(), AppError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE sessions SET execution_mode = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, mode, now_iso()],
        )?;
        Ok(())
    }

    pub fn set_session_project(&self, id: &str, project_id: Option<&str>) -> Result<(), AppError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE sessions SET project_id = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, project_id, now_iso()],
        )?;
        Ok(())
    }

    pub fn set_session_mcp(&self, id: &str, mcp_ids: &[String]) -> Result<(), AppError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE sessions SET mcp_ids = ?2 WHERE id = ?1",
            params![id, serde_json::to_string(mcp_ids)?],
        )?;
        Ok(())
    }

    pub fn set_session_goal(&self, id: &str, goal: Option<&str>) -> Result<(), AppError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE sessions SET goal = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, goal, now_iso()],
        )?;
        Ok(())
    }

    pub fn set_pi_session(
        &self,
        session_id: &str,
        session_path: Option<&str>,
    ) -> Result<(), AppError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE sessions SET pi_session_path = ?2 WHERE id = ?1",
            params![session_id, session_path],
        )?;
        Ok(())
    }

    pub fn pi_session_path(&self, session_id: &str) -> Result<Option<String>, AppError> {
        let conn = self.conn.lock().unwrap();
        let path = conn
            .query_row(
                "SELECT pi_session_path FROM sessions WHERE id = ?1",
                params![session_id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten();
        Ok(path)
    }

    pub fn set_pi_leaf(&self, session_id: &str, leaf_id: Option<&str>) -> Result<(), AppError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE sessions SET pi_leaf_id = ?2 WHERE id = ?1",
            params![session_id, leaf_id],
        )?;
        Ok(())
    }

    pub fn pi_leaf_id(&self, session_id: &str) -> Result<Option<String>, AppError> {
        let conn = self.conn.lock().unwrap();
        let leaf = conn
            .query_row(
                "SELECT pi_leaf_id FROM sessions WHERE id = ?1",
                params![session_id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten();
        Ok(leaf)
    }

    /// `firstKeptEntryId` reported by pi after a `/compact`. pi exposes no
    /// compaction epoch, so this column is the whole compaction bookkeeping;
    /// a response without it leaves the stored value alone.
    pub fn set_first_kept_entry_id(
        &self,
        session_id: &str,
        first_kept_entry_id: &str,
    ) -> Result<(), AppError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE sessions SET first_kept_entry_id = ?2 WHERE id = ?1",
            params![session_id, first_kept_entry_id],
        )?;
        Ok(())
    }

    pub fn first_kept_entry_id(&self, session_id: &str) -> Result<Option<String>, AppError> {
        let conn = self.conn.lock().unwrap();
        let id = conn
            .query_row(
                "SELECT first_kept_entry_id FROM sessions WHERE id = ?1",
                params![session_id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?;
        Ok(id.flatten())
    }

    pub fn message_count(&self, session_id: &str) -> Result<i64, AppError> {
        let conn = self.conn.lock().unwrap();
        let count = conn.query_row(
            "SELECT COUNT(*) FROM messages WHERE session_id = ?1",
            params![session_id],
            |row| row.get(0),
        )?;
        Ok(count)
    }

    /// Whether at least one assistant turn finished successfully. Only a settled
    /// turn can have written entries into pi's session file, so this — not the
    /// raw message count — decides whether a missing session file is history
    /// loss (hard error) or a first turn that died before pi persisted anything
    /// (retryable with a fresh session). A `streaming` or `error` placeholder
    /// does not count.
    pub fn has_settled_turn(&self, session_id: &str) -> Result<bool, AppError> {
        let conn = self.conn.lock().unwrap();
        let settled: i64 = conn.query_row(
            "SELECT EXISTS(
                 SELECT 1 FROM messages
                 WHERE session_id = ?1 AND role = 'assistant' AND status = 'done'
             )",
            params![session_id],
            |row| row.get(0),
        )?;
        Ok(settled != 0)
    }

    /// Stores the prompt composition measured at the start of a pi run.
    pub fn update_usage_context(
        &self,
        session_id: &str,
        context_window: Option<u64>,
        reserve_tokens: u64,
        system_tokens: u64,
        skills_tokens: u64,
        tools_tokens: u64,
    ) -> Result<(), AppError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO session_usage
             (session_id, context_window, compaction_reserve_tokens, system_prompt_tokens, skills_tokens, tools_tokens, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(session_id) DO UPDATE SET
               context_window = COALESCE(excluded.context_window, session_usage.context_window),
               compaction_reserve_tokens = excluded.compaction_reserve_tokens,
               system_prompt_tokens = excluded.system_prompt_tokens,
               skills_tokens = excluded.skills_tokens,
               tools_tokens = excluded.tools_tokens,
               updated_at = excluded.updated_at",
            params![
                session_id,
                context_window.map(|value| value as i64),
                reserve_tokens as i64,
                system_tokens as i64,
                skills_tokens as i64,
                tools_tokens as i64,
                now_iso()
            ],
        )?;
        Ok(())
    }

    pub fn set_usage_context_window(
        &self,
        session_id: &str,
        context_window: u64,
    ) -> Result<(), AppError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO session_usage (session_id, context_window, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(session_id) DO UPDATE SET
               context_window = excluded.context_window,
               updated_at = excluded.updated_at",
            params![session_id, context_window as i64, now_iso()],
        )?;
        Ok(())
    }

    /// Adds one provider usage sample to the cumulative session totals.
    pub fn record_usage(&self, session_id: &str, delta: &UsageDelta) -> Result<(), AppError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO session_usage
             (session_id, input_tokens, output_tokens, cache_read_tokens, cache_write_tokens,
              total_tokens, total_cost, last_context_tokens, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(session_id) DO UPDATE SET
               input_tokens = session_usage.input_tokens + excluded.input_tokens,
               output_tokens = session_usage.output_tokens + excluded.output_tokens,
               cache_read_tokens = session_usage.cache_read_tokens + excluded.cache_read_tokens,
               cache_write_tokens = session_usage.cache_write_tokens + excluded.cache_write_tokens,
               total_tokens = session_usage.total_tokens + excluded.total_tokens,
               total_cost = CASE
                 WHEN excluded.total_cost IS NULL THEN session_usage.total_cost
                 WHEN session_usage.total_cost IS NULL THEN excluded.total_cost
                 ELSE session_usage.total_cost + excluded.total_cost
               END,
               last_context_tokens = excluded.last_context_tokens,
               updated_at = excluded.updated_at",
            params![
                session_id,
                delta.input_tokens as i64,
                delta.output_tokens as i64,
                delta.cache_read_tokens as i64,
                delta.cache_write_tokens as i64,
                delta.total_tokens as i64,
                delta.total_cost,
                delta.context_tokens as i64,
                now_iso()
            ],
        )?;
        Ok(())
    }

    pub fn session_usage(&self, session_id: &str) -> Result<SessionUsage, AppError> {
        let conn = self.conn.lock().unwrap();
        let stored = conn
            .query_row(
                "SELECT input_tokens, output_tokens, cache_read_tokens, cache_write_tokens,
                        total_tokens, total_cost, context_window, compaction_reserve_tokens,
                        last_context_tokens, system_prompt_tokens, skills_tokens, tools_tokens,
                        updated_at
                 FROM session_usage WHERE session_id = ?1",
                params![session_id],
                row_to_session_usage,
            )
            .optional()?;
        let turns: i64 = conn.query_row(
            "SELECT COUNT(*) FROM messages WHERE session_id = ?1 AND role = 'assistant'",
            params![session_id],
            |row| row.get(0),
        )?;
        let tool_calls: i64 = conn.query_row(
            "SELECT COUNT(*) FROM tool_calls WHERE session_id = ?1",
            params![session_id],
            |row| row.get(0),
        )?;
        let mut usage = stored.unwrap_or_default();
        usage.turns = turns.max(0) as u64;
        usage.tool_calls = tool_calls.max(0) as u64;
        Ok(usage)
    }

    pub fn side_questions(&self, session_id: &str) -> Result<Vec<SideQuestion>, AppError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, session_id, question, answer, model_id, created_at
             FROM side_questions WHERE session_id = ?1 ORDER BY created_at ASC, rowid ASC",
        )?;
        let rows = stmt.query_map(params![session_id], |row| {
            Ok(SideQuestion {
                id: row.get("id")?,
                session_id: row.get("session_id")?,
                question: row.get("question")?,
                answer: row.get("answer")?,
                model_id: row.get("model_id")?,
                created_at: row.get("created_at")?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn insert_side_question(
        &self,
        session_id: &str,
        question: &str,
        answer: &str,
        model_id: &str,
    ) -> Result<SideQuestion, AppError> {
        let side = SideQuestion {
            id: format!("btw-{}", uuid::Uuid::new_v4()),
            session_id: session_id.to_string(),
            question: question.to_string(),
            answer: answer.to_string(),
            model_id: model_id.to_string(),
            created_at: now_iso(),
        };
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO side_questions (id, session_id, question, answer, model_id, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                side.id,
                side.session_id,
                side.question,
                side.answer,
                side.model_id,
                side.created_at
            ],
        )?;
        Ok(side)
    }

    pub fn list_session_vault(
        &self,
        session_id: &str,
    ) -> Result<Vec<crate::models::VaultEntry>, AppError> {
        let raw_rows = {
            let conn = self.conn.lock().unwrap();
            let mut stmt = conn.prepare(
                "SELECT session_id, token, original, category, source, created_at
                 FROM session_vault
                 WHERE session_id = ?1
                 ORDER BY created_at ASC, rowid ASC",
            )?;
            let rows = stmt.query_map(params![session_id], |row| {
                Ok(crate::models::VaultEntry {
                    session_id: row.get(0)?,
                    token: row.get(1)?,
                    original: row.get(2)?,
                    category: row.get(3)?,
                    source: row.get(4)?,
                    created_at: row.get(5)?,
                })
            })?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let mut entries = Vec::with_capacity(raw_rows.len());
        for mut entry in raw_rows {
            entry.original = self.cipher.decrypt(&entry.original)?;
            entries.push(entry);
        }
        Ok(entries)
    }

    pub fn insert_vault_entries(
        &self,
        entries: &[crate::models::VaultEntry],
    ) -> Result<(), AppError> {
        if entries.is_empty() {
            return Ok(());
        }
        let conn = self.conn.lock().unwrap();
        let mut known_originals: HashMap<String, HashSet<String>> = HashMap::new();
        for entry in entries {
            if known_originals.contains_key(&entry.session_id) {
                continue;
            }
            let mut stmt =
                conn.prepare("SELECT original FROM session_vault WHERE session_id = ?1")?;
            let stored = stmt
                .query_map(params![entry.session_id], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            let mut set = HashSet::new();
            for raw in stored {
                set.insert(self.cipher.decrypt(&raw)?);
            }
            known_originals.insert(entry.session_id.clone(), set);
        }

        let mut stmt = conn.prepare(
            "INSERT OR IGNORE INTO session_vault
                (session_id, token, original, category, source, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        for entry in entries {
            let set = known_originals.entry(entry.session_id.clone()).or_default();
            if !set.insert(entry.original.clone()) {
                continue;
            }
            let encrypted = self.cipher.encrypt(&entry.original)?;
            stmt.execute(params![
                entry.session_id,
                entry.token,
                encrypted,
                entry.category,
                entry.source,
                entry.created_at
            ])?;
        }
        Ok(())
    }

    pub fn remove_vault_entry(&self, session_id: &str, token: &str) -> Result<(), AppError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "DELETE FROM session_vault WHERE session_id = ?1 AND token = ?2",
            params![session_id, token],
        )?;
        Ok(())
    }

    pub fn touch_session(
        &self,
        id: &str,
        preview: Option<&str>,
        title: Option<&str>,
    ) -> Result<(), AppError> {
        let conn = self.conn.lock().unwrap();
        let now = now_iso();
        if let Some(title) = title {
            conn.execute(
                "UPDATE sessions SET title = ?2, updated_at = ?3, preview = COALESCE(?4, preview) WHERE id = ?1",
                params![id, title, now, preview],
            )?;
        } else {
            conn.execute(
                "UPDATE sessions SET updated_at = ?2, preview = COALESCE(?3, preview) WHERE id = ?1",
                params![id, now, preview],
            )?;
        }
        Ok(())
    }

    pub fn messages(&self, session_id: &str) -> Result<Vec<ChatMessage>, AppError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, session_id, role, content, thinking, attachments, timeline_json, steps_json,
                    status, created_at
             FROM messages WHERE session_id = ?1 ORDER BY created_at ASC, rowid ASC",
        )?;
        let mut messages = stmt
            .query_map(params![session_id], row_to_message)?
            .collect::<Result<Vec<_>, _>>()?;

        let mut tool_stmt = conn.prepare(
            "SELECT id, server_id, server_name, tool_name, args, result, status, duration_ms, created_at
             FROM tool_calls WHERE message_id = ?1 ORDER BY created_at ASC, rowid ASC",
        )?;
        for message in &mut messages {
            let calls = tool_stmt
                .query_map(params![message.id], row_to_tool_call)?
                .collect::<Result<Vec<_>, _>>()?;
            message.tool_calls = calls;
        }
        Ok(messages)
    }

    pub fn message_belongs_to_session(
        &self,
        message_id: &str,
        session_id: &str,
    ) -> Result<bool, AppError> {
        let conn = self.conn.lock().unwrap();
        let found: Option<String> = conn
            .query_row(
                "SELECT session_id FROM messages WHERE id = ?1",
                params![message_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(found.as_deref() == Some(session_id))
    }

    pub fn applied_proposal(
        &self,
        message_id: &str,
    ) -> Result<Option<crate::learn::ApplyReport>, AppError> {
        let conn = self.conn.lock().unwrap();
        let raw: Option<String> = conn
            .query_row(
                "SELECT report_json FROM applied_proposals WHERE message_id = ?1",
                params![message_id],
                |row| row.get(0),
            )
            .optional()?;
        raw.map(|raw| parse_applied_report(message_id, &raw))
            .transpose()
    }

    pub fn applied_proposals(
        &self,
    ) -> Result<HashMap<String, crate::learn::ApplyReport>, AppError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt =
            conn.prepare("SELECT message_id, report_json FROM applied_proposals ORDER BY rowid")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut reports = HashMap::new();
        for row in rows {
            let (message_id, raw) = row?;
            reports.insert(message_id.clone(), parse_applied_report(&message_id, &raw)?);
        }
        Ok(reports)
    }

    pub fn applied_proposals_for_session(
        &self,
        session_id: &str,
    ) -> Result<HashMap<String, crate::learn::ApplyReport>, AppError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT message_id, report_json FROM applied_proposals
             WHERE session_id = ?1 ORDER BY rowid",
        )?;
        let rows = stmt.query_map(params![session_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut reports = HashMap::new();
        for row in rows {
            let (message_id, raw) = row?;
            reports.insert(message_id.clone(), parse_applied_report(&message_id, &raw)?);
        }
        Ok(reports)
    }

    pub fn record_applied_proposal(
        &self,
        message_id: &str,
        session_id: &str,
        report_json: &str,
    ) -> Result<(), AppError> {
        let conn = self.conn.lock().unwrap();
        let result = conn.execute(
            "INSERT INTO applied_proposals (message_id, session_id, report_json, applied_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![message_id, session_id, report_json, now_iso()],
        );
        match result {
            Ok(_) => Ok(()),
            Err(rusqlite::Error::SqliteFailure(code, _))
                if code.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                Err(AppError::Other(
                    "This learning proposal was already applied".into(),
                ))
            }
            Err(error) => Err(error.into()),
        }
    }

    pub fn insert_message(
        &self,
        session_id: &str,
        role: &str,
        content: &str,
        thinking: Option<&str>,
        attachments: &[Attachment],
        status: &str,
    ) -> Result<ChatMessage, AppError> {
        let id = format!("msg-{}", uuid::Uuid::new_v4());
        let now = now_iso();
        let attachments_json = serde_json::to_string(attachments)?;
        {
            let conn = self.conn.lock().unwrap();
            conn.execute(
                "INSERT INTO messages (id, session_id, role, content, thinking, attachments, status, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![id, session_id, role, content, thinking, attachments_json, status, now],
            )?;
        }
        Ok(ChatMessage {
            id,
            session_id: session_id.to_string(),
            role: role.to_string(),
            content: content.to_string(),
            thinking: thinking.map(str::to_string),
            tool_calls: Vec::new(),
            timeline: Vec::new(),
            steps: Vec::new(),
            attachments: attachments.to_vec(),
            created_at: now,
            status: status.to_string(),
        })
    }

    /// The whole row a finished turn writes: answer, thinking, status and the
    /// chronology of intermediate segments. One writer, so the answer can never
    /// be persisted without the timeline it was cut out of.
    pub fn update_message(&self, id: &str, write: MessageWrite<'_>) -> Result<(), AppError> {
        let timeline = serde_json::to_string(write.timeline)?;
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE messages SET content = ?2, thinking = ?3, status = ?4, timeline_json = ?5
             WHERE id = ?1",
            params![id, write.content, write.thinking, write.status, timeline],
        )?;
        Ok(())
    }

    /// Stores the checklist the model wrote with `update_steps` for one turn.
    pub fn set_message_steps(&self, id: &str, steps: &[PlanStep]) -> Result<(), AppError> {
        let steps = serde_json::to_string(steps)?;
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE messages SET steps_json = ?2 WHERE id = ?1",
            params![id, steps],
        )?;
        Ok(())
    }

    pub fn insert_tool_call(
        &self,
        message_id: &str,
        session_id: &str,
        call: &ToolCall,
    ) -> Result<(), AppError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO tool_calls
             (id, message_id, session_id, server_id, server_name, tool_name, args, result, status, duration_ms, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                call.id,
                message_id,
                session_id,
                call.server_id,
                call.server_name,
                call.tool_name,
                serde_json::to_string(&call.args)?,
                call.result.as_ref().map(serde_json::to_string).transpose()?,
                call.status,
                call.duration_ms,
                call.created_at
            ],
        )?;
        Ok(())
    }

    pub fn finish_tool_call(
        &self,
        id: &str,
        result: &ToolResult,
        status: &str,
        duration_ms: i64,
    ) -> Result<(), AppError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE tool_calls SET result = ?2, status = ?3, duration_ms = ?4 WHERE id = ?1",
            params![id, serde_json::to_string(result)?, status, duration_ms],
        )?;
        Ok(())
    }

    pub fn templates(&self) -> Result<Vec<PromptTemplate>, AppError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, title, description, prompt, category, mcp_ids, icon, builtin
             FROM prompt_templates ORDER BY builtin DESC, rowid ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let mcp_ids: String = row.get("mcp_ids")?;
            Ok(PromptTemplate {
                id: row.get("id")?,
                title: row.get("title")?,
                description: row.get("description")?,
                prompt: row.get("prompt")?,
                category: row.get("category")?,
                mcp_ids: serde_json::from_str(&mcp_ids).unwrap_or_default(),
                icon: row.get("icon")?,
                builtin: row.get::<_, i32>("builtin")? == 1,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn mcp_servers(&self) -> Result<Vec<McpServer>, AppError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, name, short_name, description, transport, endpoint, exposure, tools, command, args,
                    headers, env, enabled, requires_key, status, status_detail,
                    latency_ms, last_checked_at, badge, category
             FROM mcp_configs WHERE category = 'managed' ORDER BY rowid ASC",
        )?;
        let rows = stmt.query_map([], row_to_mcp)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn mcp_server(&self, id: &str) -> Result<McpServer, AppError> {
        self.mcp_servers()?
            .into_iter()
            .find(|s| s.id == id)
            .ok_or_else(|| AppError::Other("MCP server not found".into()))
    }

    pub fn set_mcp_enabled(&self, id: &str, enabled: bool) -> Result<(), AppError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE mcp_configs SET enabled = ?2 WHERE id = ?1",
            params![id, enabled as i32],
        )?;
        Ok(())
    }

    pub fn update_mcp_health(
        &self,
        id: &str,
        status: &str,
        detail: Option<&str>,
        latency_ms: Option<i64>,
    ) -> Result<(), AppError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE mcp_configs SET status = ?2, status_detail = ?3, latency_ms = ?4, last_checked_at = ?5 WHERE id = ?1",
            params![id, status, detail, latency_ms, now_iso()],
        )?;
        Ok(())
    }

    pub fn projects(&self) -> Result<Vec<Project>, AppError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT p.*, (SELECT COUNT(*) FROM sessions s WHERE s.project_id = p.id) AS chat_count
             FROM projects p ORDER BY p.sort_order ASC, p.created_at ASC",
        )?;
        let rows = stmt.query_map([], row_to_project)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn project(&self, id: &str) -> Result<Project, AppError> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT p.*, (SELECT COUNT(*) FROM sessions s WHERE s.project_id = p.id) AS chat_count
             FROM projects p WHERE p.id = ?1",
            params![id],
            row_to_project,
        )
        .map_err(|error| match error {
            rusqlite::Error::QueryReturnedNoRows => AppError::Other("Project not found".into()),
            other => other.into(),
        })
    }

    pub fn insert_project(&self, input: &CreateProjectInput) -> Result<Project, AppError> {
        let id = format!("prj-{}", uuid::Uuid::new_v4());
        let now = now_iso();
        // A new project starts with the globally enabled skills; project-local
        // and repo skills stay opt-in.
        let enabled_skill_ids = self.global_enabled_skill_ids()?;
        {
            let conn = self.conn.lock().unwrap();
            let sort_order: i64 = conn.query_row(
                "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM projects",
                [],
                |row| row.get(0),
            )?;
            conn.execute(
                "INSERT INTO projects
                 (id, name, description, folders, mcp_ids, enabled_skill_ids, rules_markdown,
                  rules_token_budget, customizations_token_budget, sort_order, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, '', 20000, 20000, ?7, ?8, ?8)",
                params![
                    id,
                    input.name,
                    input.description,
                    serde_json::to_string(&input.folders)?,
                    serde_json::to_string(&input.mcp_ids)?,
                    serde_json::to_string(&enabled_skill_ids)?,
                    sort_order,
                    now
                ],
            )?;
        }
        self.project(&id)
    }

    pub fn update_project(
        &self,
        id: &str,
        input: &UpdateProjectInput,
    ) -> Result<Project, AppError> {
        let current = self.project(id)?;
        let name = input.name.clone().unwrap_or(current.name);
        let description = input.description.clone().unwrap_or(current.description);
        let rules_markdown = input
            .rules_markdown
            .clone()
            .unwrap_or(current.rules_markdown);
        let rules_budget = input
            .rules_token_budget
            .unwrap_or(current.rules_token_budget);
        let customizations_budget = input
            .customizations_token_budget
            .unwrap_or(current.customizations_token_budget);
        let mcp_ids = input.mcp_ids.clone().unwrap_or(current.mcp_ids);
        let sort_order = input.sort_order.unwrap_or(current.sort_order);
        let inherit_global_rules = input
            .inherit_global_rules
            .unwrap_or(current.inherit_global_rules);
        let disabled_rule_files = input
            .disabled_rule_files
            .clone()
            .unwrap_or(current.disabled_rule_files);
        let default_connection_id = input
            .default_connection_id
            .clone()
            .unwrap_or(current.default_connection_id);
        let default_model_id = input
            .default_model_id
            .clone()
            .unwrap_or(current.default_model_id);
        let default_thinking_level = input
            .default_thinking_level
            .clone()
            .unwrap_or(current.default_thinking_level);
        let default_execution_mode = input
            .default_execution_mode
            .clone()
            .unwrap_or(current.default_execution_mode);
        let builtin_overrides = input
            .builtin_overrides
            .clone()
            .unwrap_or(current.builtin_overrides);
        {
            let conn = self.conn.lock().unwrap();
            conn.execute(
                "UPDATE projects SET name = ?2, description = ?3, rules_markdown = ?4,
                    rules_token_budget = ?5, customizations_token_budget = ?6,
                    mcp_ids = ?7, sort_order = ?8, inherit_global_rules = ?9,
                    disabled_rule_files = ?10, default_connection_id = ?11,
                    default_model_id = ?12, default_thinking_level = ?13,
                    default_execution_mode = ?14, builtin_overrides_json = ?15,
                    updated_at = ?16 WHERE id = ?1",
                params![
                    id,
                    name,
                    description,
                    rules_markdown,
                    rules_budget,
                    customizations_budget,
                    serde_json::to_string(&mcp_ids)?,
                    sort_order,
                    inherit_global_rules,
                    serde_json::to_string(&disabled_rule_files)?,
                    default_connection_id,
                    default_model_id,
                    default_thinking_level,
                    default_execution_mode,
                    serde_json::to_string(&builtin_overrides)?,
                    now_iso()
                ],
            )?;
        }
        self.project(id)
    }

    pub fn delete_project(&self, id: &str) -> Result<(), AppError> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM projects WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn add_project_folder(&self, id: &str, folder: &str) -> Result<Project, AppError> {
        let project = self.project(id)?;
        let mut folders = project.folders;
        if !folders.iter().any(|existing| existing == folder) {
            folders.push(folder.to_string());
        }
        {
            let conn = self.conn.lock().unwrap();
            conn.execute(
                "UPDATE projects SET folders = ?2, updated_at = ?3 WHERE id = ?1",
                params![id, serde_json::to_string(&folders)?, now_iso()],
            )?;
        }
        self.project(id)
    }

    pub fn remove_project_folder(&self, id: &str, folder: &str) -> Result<Project, AppError> {
        let project = self.project(id)?;
        let folders: Vec<String> = project
            .folders
            .into_iter()
            .filter(|path| path != folder)
            .collect();
        {
            let conn = self.conn.lock().unwrap();
            conn.execute(
                "UPDATE projects SET folders = ?2, updated_at = ?3 WHERE id = ?1",
                params![id, serde_json::to_string(&folders)?, now_iso()],
            )?;
        }
        self.project(id)
    }

    /// The masking categories that apply to a chat: the project's policy when
    /// the chat belongs to one, otherwise the global setting. A missing or
    /// empty document means the built-in defaults, and a partial document fills
    /// the rest from those defaults. A malformed document is an error, never a
    /// silent fall back: masking is a security setting, so a policy the app
    /// cannot read must be visible instead of quietly ignored. An unknown key is
    /// part of "cannot read": it is a typo that would otherwise leave a category
    /// at its default.
    pub fn project_masking(&self, project_id: Option<&str>) -> Result<MaskingPolicy, AppError> {
        let project_raw = match project_id {
            Some(project_id) => {
                let conn = self.conn.lock().unwrap();
                conn.query_row(
                    "SELECT masking_json FROM projects WHERE id = ?1",
                    params![project_id],
                    |row| row.get::<_, String>(0),
                )
                .optional()?
                .filter(|raw| {
                    let trimmed = raw.trim();
                    !trimmed.is_empty() && trimmed != "{}"
                })
            }
            None => None,
        };
        let raw = match project_raw {
            Some(raw) => Some(raw),
            None => self
                .get_setting(MASKING_SETTING)?
                .filter(|raw| !raw.trim().is_empty()),
        };
        let Some(raw) = raw else {
            return Ok(MaskingPolicy::default());
        };
        parse_masking_policy(&raw)
    }

    pub fn set_project_masking(
        &self,
        project_id: &str,
        policy: &MaskingPolicy,
    ) -> Result<(), AppError> {
        let conn = self.conn.lock().unwrap();
        let updated = conn.execute(
            "UPDATE projects SET masking_json = ?2, updated_at = ?3 WHERE id = ?1",
            params![project_id, serde_json::to_string(policy)?, now_iso()],
        )?;
        if updated == 0 {
            return Err(AppError::Other("Project not found".into()));
        }
        Ok(())
    }

    /// Global rules Markdown for chats without a project (and projects that
    /// inherit them). Unset means empty; the stored text is returned exactly.
    pub fn global_rules_markdown(&self) -> Result<String, AppError> {
        Ok(self
            .get_setting(GLOBAL_RULES_MARKDOWN_KEY)?
            .unwrap_or_default())
    }

    pub fn set_global_rules(&self, markdown: &str) -> Result<(), AppError> {
        self.set_setting(GLOBAL_RULES_MARKDOWN_KEY, markdown)
    }

    /// Global UI scale. Unset means 1.0; a corrupt stored value is an error
    /// rather than a silent reset, so a bad database never changes the UI
    /// behind the user's back.
    pub fn ui_scale(&self) -> Result<f64, AppError> {
        match self.get_setting(UI_SCALE_SETTING)? {
            None => Ok(1.0),
            Some(raw) => {
                let scale = raw
                    .trim()
                    .parse::<f64>()
                    .map_err(|error| AppError::Other(format!("ui_scale is invalid: {error}")))?;
                quantize_ui_scale(scale)
            }
        }
    }

    /// Validates and stores the UI scale, returning the quantized value.
    pub fn set_ui_scale(&self, scale: f64) -> Result<f64, AppError> {
        let stored = quantize_ui_scale(scale)?;
        self.set_setting(UI_SCALE_SETTING, &stored.to_string())?;
        Ok(stored)
    }

    /// Global UI locale. Unset means `"en"`; a corrupt stored value is an error.
    pub fn ui_locale(&self) -> Result<String, AppError> {
        match self.get_setting(UI_LOCALE_SETTING)? {
            None => Ok("en".to_string()),
            Some(raw) => validate_ui_locale(&raw),
        }
    }

    /// Validates and stores the UI locale (`"en"` or `"ru"`).
    pub fn set_ui_locale(&self, locale: &str) -> Result<String, AppError> {
        let stored = validate_ui_locale(locale)?;
        self.set_setting(UI_LOCALE_SETTING, &stored)?;
        Ok(stored)
    }

    /// Global enablement for chats without a project. Absent means empty; a
    /// present but malformed value is an error, never a silent empty list.
    pub fn global_enabled_skill_ids(&self) -> Result<Vec<String>, AppError> {
        match self.get_setting(GLOBAL_ENABLED_SKILL_IDS_KEY)? {
            None => Ok(Vec::new()),
            Some(raw) => Ok(serde_json::from_str(&raw).map_err(|error| {
                AppError::Other(format!("global_enabled_skill_ids is invalid: {error}"))
            })?),
        }
    }

    pub fn set_global_skill_enabled(&self, skill_id: &str, enabled: bool) -> Result<(), AppError> {
        let mut enabled_ids = self.global_enabled_skill_ids()?;
        if enabled {
            if !enabled_ids.iter().any(|id| id == skill_id) {
                enabled_ids.push(skill_id.to_string());
            }
        } else {
            enabled_ids.retain(|id| id != skill_id);
        }
        self.set_setting(
            GLOBAL_ENABLED_SKILL_IDS_KEY,
            &serde_json::to_string(&enabled_ids)?,
        )
    }

    /// Replaces the whole global enablement list. Used by rollback to restore
    /// the exact pre-apply state.
    pub fn set_global_enabled_skill_ids(&self, ids: &[String]) -> Result<(), AppError> {
        self.set_setting(GLOBAL_ENABLED_SKILL_IDS_KEY, &serde_json::to_string(ids)?)
    }

    /// Writes one skill ID into a project's enabled list. Discovery and the
    /// commands own validation; this method only persists the JSON array.
    pub fn set_project_skill_enabled(
        &self,
        project_id: &str,
        skill_id: &str,
        enabled: bool,
    ) -> Result<(), AppError> {
        let project = self.project(project_id)?;
        let mut enabled_ids = project.enabled_skill_ids;
        if enabled {
            if !enabled_ids.iter().any(|id| id == skill_id) {
                enabled_ids.push(skill_id.to_string());
            }
        } else {
            enabled_ids.retain(|id| id != skill_id);
        }
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE projects SET enabled_skill_ids = ?2, updated_at = ?3 WHERE id = ?1",
            params![project_id, serde_json::to_string(&enabled_ids)?, now_iso()],
        )?;
        Ok(())
    }

    /// Replaces a project's whole enablement list. Used by rollback to restore
    /// the exact pre-apply state.
    pub fn set_project_enabled_skill_ids(
        &self,
        project_id: &str,
        ids: &[String],
    ) -> Result<(), AppError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE projects SET enabled_skill_ids = ?2, updated_at = ?3 WHERE id = ?1",
            params![project_id, serde_json::to_string(ids)?, now_iso()],
        )?;
        Ok(())
    }

    /// Adds or removes one absolute rule-file path without duplicates.
    pub fn set_project_rule_file_disabled(
        &self,
        project_id: &str,
        path: &str,
        disabled: bool,
    ) -> Result<(), AppError> {
        let project = self.project(project_id)?;
        let mut paths = project.disabled_rule_files;
        if disabled {
            if !paths.iter().any(|existing| existing == path) {
                paths.push(path.to_string());
            }
        } else {
            paths.retain(|existing| existing != path);
        }
        let conn = self.conn.lock().unwrap();
        let updated = conn.execute(
            "UPDATE projects SET disabled_rule_files = ?2, updated_at = ?3 WHERE id = ?1",
            params![project_id, serde_json::to_string(&paths)?, now_iso()],
        )?;
        if updated == 0 {
            return Err(AppError::Other("Project not found".into()));
        }
        Ok(())
    }

    pub fn set_project_inherit_global_rules(
        &self,
        project_id: &str,
        inherit: bool,
    ) -> Result<(), AppError> {
        let conn = self.conn.lock().unwrap();
        let updated = conn.execute(
            "UPDATE projects SET inherit_global_rules = ?2, updated_at = ?3 WHERE id = ?1",
            params![project_id, inherit, now_iso()],
        )?;
        if updated == 0 {
            return Err(AppError::Other("Project not found".into()));
        }
        Ok(())
    }

    pub fn log_audit(
        &self,
        session_id: Option<&str>,
        project_id: Option<&str>,
        kind: &str,
        payload: &str,
    ) -> Result<(), AppError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO audit_log (id, session_id, project_id, kind, payload, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                format!("audit-{}", uuid::Uuid::new_v4()),
                session_id,
                project_id,
                kind,
                payload,
                now_iso()
            ],
        )?;
        Ok(())
    }

    pub fn audit_events(&self, limit: usize) -> Result<Vec<AuditEvent>, AppError> {
        self.audit_events_filtered(None, None, None, None, limit)
    }

    pub fn audit_events_filtered(
        &self,
        kind: Option<&str>,
        query: Option<&str>,
        session_id: Option<&str>,
        project_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<AuditEvent>, AppError> {
        let conn = self.conn.lock().unwrap();
        let kind_filter = kind.map(str::trim).filter(|s| !s.is_empty());
        let session_filter = session_id.map(str::trim).filter(|s| !s.is_empty());
        let project_filter = project_id.map(str::trim).filter(|s| !s.is_empty());
        let query_lower = query
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_lowercase());

        let mut clauses: Vec<&str> = Vec::new();
        let mut owned_params: Vec<String> = Vec::new();
        if let Some(k) = kind_filter {
            clauses.push("kind = ?");
            owned_params.push(k.to_string());
        }
        if let Some(s) = session_filter {
            clauses.push("session_id = ?");
            owned_params.push(s.to_string());
        }
        if let Some(p) = project_filter {
            clauses.push("project_id = ?");
            owned_params.push(p.to_string());
        }

        let where_sql = if clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", clauses.join(" AND "))
        };
        let sql = if query_lower.is_some() {
            format!(
                "SELECT id, session_id, project_id, kind, payload, created_at
                 FROM audit_log {where_sql} ORDER BY created_at DESC"
            )
        } else {
            format!(
                "SELECT id, session_id, project_id, kind, payload, created_at
                 FROM audit_log {where_sql} ORDER BY created_at DESC LIMIT {limit}"
            )
        };

        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(owned_params.iter()), |row| {
            Ok(AuditEvent {
                id: row.get("id")?,
                session_id: row.get("session_id")?,
                project_id: row.get("project_id")?,
                kind: row.get("kind")?,
                payload: row.get("payload")?,
                created_at: row.get("created_at")?,
            })
        })?;

        let mut events = Vec::new();
        for row in rows {
            let event = row?;
            if let Some(ref q) = query_lower {
                let matches = event.kind.to_lowercase().contains(q)
                    || event.payload.to_lowercase().contains(q)
                    || event
                        .session_id
                        .as_deref()
                        .is_some_and(|s| s.to_lowercase().contains(q))
                    || event
                        .project_id
                        .as_deref()
                        .is_some_and(|p| p.to_lowercase().contains(q));
                if !matches {
                    continue;
                }
            }
            events.push(event);
            if events.len() >= limit {
                break;
            }
        }
        Ok(events)
    }

    pub fn audit_event_kinds(&self) -> Result<Vec<String>, AppError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT DISTINCT kind FROM audit_log ORDER BY kind ASC")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn search_messages_fts(
        &self,
        query: &str,
        project_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SearchHit>, AppError> {
        let Some(fts_query) = build_fts_query(query) else {
            return Ok(Vec::new());
        };
        let capped = limit.clamp(1, 100);
        let project_filter = project_id.map(str::trim).filter(|s| !s.is_empty());
        let conn = self.conn.lock().unwrap();
        if let Some(pid) = project_filter {
            let mut stmt = conn.prepare(
                "SELECT m.id AS message_id,
                        m.session_id AS session_id,
                        s.title AS session_title,
                        s.project_id AS project_id,
                        m.role AS role,
                        snippet(messages_fts, 3, '[[', ']]', '…', 18) AS snippet,
                        m.created_at AS created_at
                 FROM messages_fts
                 JOIN messages m ON m.id = messages_fts.message_id
                 JOIN sessions s ON s.id = m.session_id
                 WHERE messages_fts MATCH ?1 AND s.project_id = ?2
                 ORDER BY bm25(messages_fts), m.created_at DESC
                 LIMIT ?3",
            )?;
            let rows = stmt.query_map(params![fts_query, pid, capped as i64], row_to_search_hit)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        } else {
            let mut stmt = conn.prepare(
                "SELECT m.id AS message_id,
                        m.session_id AS session_id,
                        s.title AS session_title,
                        s.project_id AS project_id,
                        m.role AS role,
                        snippet(messages_fts, 3, '[[', ']]', '…', 18) AS snippet,
                        m.created_at AS created_at
                 FROM messages_fts
                 JOIN messages m ON m.id = messages_fts.message_id
                 JOIN sessions s ON s.id = m.session_id
                 WHERE messages_fts MATCH ?1
                 ORDER BY bm25(messages_fts), m.created_at DESC
                 LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![fts_query, capped as i64], row_to_search_hit)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        }
    }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>, AppError> {
        let conn = self.conn.lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT value FROM app_settings WHERE key = ?1",
                params![key],
                |row| row.get::<_, String>(0),
            )
            .optional()?)
    }

    pub fn settings_with_prefix(&self, prefix: &str) -> Result<Vec<(String, String)>, AppError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT key, value FROM app_settings WHERE key LIKE ?1")?;
        let rows = stmt.query_map(params![format!("{prefix}%")], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), AppError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO app_settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    /// One-time cleanup of artifacts imported from other agent harnesses.
    ///
    /// Guarded by [`HERMETIC_MIGRATION_KEY`]: it runs once, in a transaction,
    /// and a second call is a no-op. [`Db::open`] and [`Db::open_in_memory`]
    /// call it after the column migrations so every connection sees the same
    /// owned state.
    pub fn run_hermetic_isolation_v1(&self) -> Result<(), AppError> {
        let mut conn = self.conn.lock().unwrap();
        let already: Option<String> = conn
            .query_row(
                "SELECT value FROM app_settings WHERE key = ?1",
                params![HERMETIC_MIGRATION_KEY],
                |row| row.get(0),
            )
            .optional()?;
        if already.is_some() {
            return Ok(());
        }

        let tx = conn.transaction()?;

        // 1. Only rows created by G Harness may survive.
        let removed: Vec<String> = {
            let mut stmt = tx.prepare("SELECT id FROM mcp_configs WHERE id NOT LIKE 'mcp-%'")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        for id in &removed {
            tx.execute("DELETE FROM mcp_configs WHERE id = ?1", params![id])?;
        }

        // 2. No project or session may still reference a removed server.
        let remaining: HashSet<String> = {
            let mut stmt = tx.prepare("SELECT id FROM mcp_configs")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            rows.collect::<Result<HashSet<_>, _>>()?
        };
        let project_servers: Vec<(String, String)> = {
            let mut stmt = tx.prepare("SELECT id, mcp_ids FROM projects")?;
            let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        for (id, raw) in project_servers {
            let ids: Vec<String> = serde_json::from_str(&raw).unwrap_or_default();
            let kept: Vec<String> = ids
                .into_iter()
                .filter(|server_id| remaining.contains(server_id))
                .collect();
            tx.execute(
                "UPDATE projects SET mcp_ids = ?2 WHERE id = ?1",
                params![id, serde_json::to_string(&kept)?],
            )?;
        }
        let session_servers: Vec<(String, String)> = {
            let mut stmt = tx.prepare("SELECT id, mcp_ids FROM sessions")?;
            let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        for (id, raw) in session_servers {
            let ids: Vec<String> = serde_json::from_str(&raw).unwrap_or_default();
            let kept: Vec<String> = ids
                .into_iter()
                .filter(|server_id| remaining.contains(server_id))
                .collect();
            tx.execute(
                "UPDATE sessions SET mcp_ids = ?2 WHERE id = ?1",
                params![id, serde_json::to_string(&kept)?],
            )?;
        }

        // 3. Every surviving server is owned by G Harness.
        tx.execute("UPDATE mcp_configs SET category = 'managed'", [])?;

        // 4. Keep only skill IDs that still resolve in the owned stores, and
        //    map legacy `skill-file:` entries that point into a repo store.
        let project_skills: Vec<(String, String)> = {
            let mut stmt = tx.prepare("SELECT id, enabled_skill_ids FROM projects")?;
            let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        for (id, raw) in project_skills {
            let rewritten = rewrite_enabled_skill_ids(self.config_dir(), &id, &raw)?;
            tx.execute(
                "UPDATE projects SET enabled_skill_ids = ?2 WHERE id = ?1",
                params![id, rewritten],
            )?;
        }

        // 5. The migration never auto-enables a global skill.
        tx.execute(
            "INSERT OR IGNORE INTO app_settings (key, value)
             VALUES ('global_enabled_skill_ids', '[]')",
            [],
        )?;

        // 6. The dead SQLite skill table is never read again.
        tx.execute("DROP TABLE IF EXISTS skills", [])?;

        // 7. Mark complete.
        tx.execute(
            "INSERT INTO app_settings (key, value) VALUES (?1, '1')
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![HERMETIC_MIGRATION_KEY],
        )?;

        tx.commit()?;
        Ok(())
    }

    /// Whether the operator opted into a warm spare process. The setting is
    /// stored like any other `app_settings` value and is OFF unless it is
    /// explicitly `1` or `true`; no schema change is involved.
    pub fn pi_warm_spare_enabled(&self) -> Result<bool, AppError> {
        let value = self.get_setting(crate::pi_pool::WARM_SPARE_SETTING)?;
        Ok(crate::pi_pool::warm_spare_enabled(value.as_deref()))
    }

    pub fn upsert_mcp_server(&self, input: &McpServerInput) -> Result<McpServer, AppError> {
        let transport = input.transport.trim().to_lowercase();
        if transport != "stdio" && transport != "http" {
            return Err(AppError::Other(
                "MCP transport must be stdio or http".into(),
            ));
        }
        let command = input
            .command
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let url = input
            .url
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        if transport == "stdio" && command.is_none() {
            return Err(AppError::Other("stdio MCP requires a command".into()));
        }
        if transport == "http" && url.is_none() {
            return Err(AppError::Other("HTTP MCP requires a URL".into()));
        }
        let exposure = normalize_mcp_exposure(input.exposure.as_deref())?;
        let endpoint = if transport == "http" {
            url.clone().unwrap_or_default()
        } else {
            let mut parts = vec![command.clone().unwrap_or_default()];
            parts.extend(
                input
                    .args
                    .iter()
                    .filter(|arg| !arg.trim().is_empty())
                    .cloned(),
            );
            parts.join(" ")
        };
        let requires_key = input
            .headers
            .as_object()
            .is_some_and(|headers| !headers.is_empty())
            || input.env.as_object().is_some_and(|env| {
                env.values()
                    .filter_map(serde_json::Value::as_str)
                    .any(|value| value.contains("${"))
            });
        let id = input
            .id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("mcp-{}", uuid::Uuid::new_v4()));
        let name = input.name.trim();
        if name.is_empty() {
            return Err(AppError::Other("MCP server name cannot be empty".into()));
        }
        {
            let conn = self.conn.lock().unwrap();
            conn.execute(
                "INSERT INTO mcp_configs
                 (id, name, short_name, description, transport, endpoint, exposure, tools, command, args,
                  headers, env, enabled, requires_key, status, status_detail, badge, category)
                 VALUES (?1, ?2, ?2, ?2, ?3, ?4, ?11, '[]', ?5, ?6, ?7, ?8, ?9, ?10,
                         'unknown', NULL, NULL, 'managed')
                 ON CONFLICT(id) DO UPDATE SET
                   name = excluded.name,
                   short_name = excluded.short_name,
                   description = excluded.description,
                   transport = excluded.transport,
                   endpoint = excluded.endpoint,
                   exposure = excluded.exposure,
                   command = excluded.command,
                   args = excluded.args,
                   headers = excluded.headers,
                   env = excluded.env,
                   enabled = excluded.enabled,
                   requires_key = excluded.requires_key,
                   category = 'managed',
                   status = 'unknown',
                   status_detail = NULL,
                   latency_ms = NULL,
                   last_checked_at = NULL",
                params![
                    id,
                    name,
                    transport,
                    endpoint,
                    command,
                    serde_json::to_string(&input.args)?,
                    serde_json::to_string(&normalize_json(&input.headers))?,
                    serde_json::to_string(&normalize_json(&input.env))?,
                    input.enabled as i32,
                    requires_key as i32,
                    exposure
                ],
            )?;
        }
        self.mcp_server(&id)
    }

    /// Persists a batch of explicitly imported servers. Import is append-only:
    /// every row keeps the caller's `mcp-<uuid>` id and is forced into the
    /// `managed` category. No project or session assignment happens here.
    pub fn upsert_mcp_servers(&self, servers: &[McpServer]) -> Result<Vec<McpServer>, AppError> {
        {
            let mut conn = self.conn.lock().unwrap();
            let tx = conn.transaction()?;
            for server in servers {
                let exposure = normalize_mcp_exposure(Some(&server.exposure))?;
                tx.execute(
                    "INSERT OR REPLACE INTO mcp_configs
                     (id, name, short_name, description, transport, endpoint, exposure, tools, command, args,
                      headers, env, enabled, requires_key, status, status_detail, latency_ms,
                      last_checked_at, badge, category)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?19, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                             ?15, ?16, ?17, ?18, 'managed')",
                    params![
                        server.id,
                        server.name,
                        server.short_name,
                        server.description,
                        server.transport,
                        server.endpoint,
                        serde_json::to_string(&server.tools)?,
                        server.command,
                        serde_json::to_string(&server.args)?,
                        serde_json::to_string(&normalize_json(&server.headers))?,
                        serde_json::to_string(&normalize_json(&server.env))?,
                        server.enabled as i32,
                        server.requires_key as i32,
                        server.status,
                        server.status_detail,
                        server.latency_ms,
                        server.last_checked_at,
                        server.badge,
                        exposure
                    ],
                )?;
            }
            tx.commit()?;
        }
        servers
            .iter()
            .map(|server| self.mcp_server(&server.id))
            .collect()
    }

    pub fn delete_mcp_server(&self, id: &str) -> Result<(), AppError> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM mcp_configs WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn model_connections(&self) -> Result<Vec<ModelConnection>, AppError> {
        let raw_rows = {
            let conn = self.conn.lock().unwrap();
            let mut stmt = conn.prepare(
                "SELECT id, name, provider, protocol, base_url, api_key, models_json, default_model_id, context_window, model_metadata_json, created_at, updated_at
                 FROM model_connections ORDER BY created_at ASC",
            )?;
            let rows = stmt.query_map([], |row| {
                let raw_key: String = row.get("api_key")?;
                let conn_row = row_to_model_connection(row)?;
                Ok((conn_row, raw_key))
            })?;
            rows.collect::<Result<Vec<_>, _>>()?
        };

        let mut connections = Vec::with_capacity(raw_rows.len());
        for (mut item, stored_key) in raw_rows {
            let plain = self.cipher.decrypt(&stored_key)?;
            item.api_key = if plain.is_empty() {
                String::new()
            } else {
                security::mask_secret(&plain)
            };
            item.api_key_set = !plain.is_empty();
            connections.push(item);
        }
        Ok(connections)
    }

    pub fn model_connection(&self, id: &str) -> Result<ModelConnection, AppError> {
        self.model_connections()?
            .into_iter()
            .find(|connection| connection.id == id)
            .ok_or_else(|| AppError::Other("Model connection not found".into()))
    }

    /// Internal use only: returns the raw key so pi can receive it.
    pub fn model_connection_with_key(&self, id: &str) -> Result<ModelConnection, AppError> {
        let mut connection = self.model_connection(id)?;
        connection.api_key = self.raw_api_key(id)?;
        connection.api_key_set = !connection.api_key.is_empty();
        Ok(connection)
    }

    pub fn active_connection_id(&self) -> Result<Option<String>, AppError> {
        let stored = self.get_setting("active_model")?;
        let connections = self.model_connections()?;
        if let Some(id) = stored.filter(|value| connections.iter().any(|c| &c.id == value)) {
            return Ok(Some(id));
        }
        Ok(connections.first().map(|connection| connection.id.clone()))
    }

    pub fn upsert_model_connection(
        &self,
        input: &ModelConnectionInput,
    ) -> Result<ModelConnection, AppError> {
        let name = input.name.trim();
        if name.is_empty() {
            return Err(AppError::Other("Connection name cannot be empty".into()));
        }
        let preset = crate::provider_presets::preset_for(&input.provider, &input.protocol)
            .ok_or_else(|| AppError::Other(format!("Unknown provider: {}", input.provider)))?;
        let native = crate::provider_presets::is_native_protocol(&input.protocol);
        if native {
            let expected = if input.protocol == crate::provider_presets::NATIVE_PROTOCOL {
                crate::provider_presets::ProviderKind::Native
            } else {
                crate::provider_presets::ProviderKind::OAuth
            };
            if input.provider == "custom" || preset.kind != expected {
                return Err(AppError::Other(
                    "This provider does not match the selected auth mode".into(),
                ));
            }
        } else if !API_PROTOCOLS.contains(&input.protocol.as_str()) {
            return Err(AppError::Other(format!(
                "Unknown protocol: {}",
                input.protocol
            )));
        }
        // Fixed endpoints cannot be changed by a client, and native providers
        // own their URL inside pi.
        let fixed_base = match preset.kind {
            crate::provider_presets::ProviderKind::Native
            | crate::provider_presets::ProviderKind::OAuth => "",
            crate::provider_presets::ProviderKind::Ollama
            | crate::provider_presets::ProviderKind::OllamaCloud => preset.base_url,
            crate::provider_presets::ProviderKind::Custom => "",
        };
        let base_url = if native || !fixed_base.is_empty() {
            fixed_base
        } else {
            input.base_url.trim().trim_end_matches('/')
        };
        if !native && !fixed_base.is_empty() {
            // Ollama endpoints are fixed; the protocol is fixed too.
        } else if !native {
            if !(base_url.starts_with("https://") || base_url.starts_with("http://")) {
                return Err(AppError::Other(
                    "Base URL must start with http:// or https://".into(),
                ));
            }
            if url::Url::parse(base_url).is_err() {
                return Err(AppError::Other("Base URL is invalid".into()));
            }
        }
        let protocol = if native {
            input.protocol.as_str()
        } else if !fixed_base.is_empty() {
            preset.protocol
        } else {
            input.protocol.as_str()
        };
        let mut models: Vec<String> = Vec::new();
        for model in &input.models {
            let model = model.trim();
            if !model.is_empty() && !models.iter().any(|existing| existing == model) {
                models.push(model.to_string());
            }
        }
        let discover_first = native
            || matches!(
                preset.kind,
                crate::provider_presets::ProviderKind::Ollama
                    | crate::provider_presets::ProviderKind::OllamaCloud
            );
        if models.is_empty() && !discover_first {
            return Err(AppError::Other(
                "A connection must contain at least one model".into(),
            ));
        }
        let default_model_id = input
            .default_model_id
            .as_deref()
            .map(str::trim)
            .filter(|value| models.iter().any(|model| model == value))
            .map(str::to_string)
            .or_else(|| models.first().cloned());
        let id = input
            .id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("model-{}", uuid::Uuid::new_v4()));

        let (created_at, existing_key, existing_metadata): (String, String, String) = {
            let conn = self.conn.lock().unwrap();
            conn.query_row(
                "SELECT created_at, api_key, model_metadata_json FROM model_connections WHERE id = ?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?
            .unwrap_or_else(|| (now_iso(), String::new(), "{}".to_string()))
        };
        let supplied_key = input
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        if let Some(key) = supplied_key {
            if !key.chars().all(|ch| ch.is_ascii_graphic()) {
                return Err(AppError::Other(
                    "API key contains spaces or non-ASCII characters; paste only the raw key"
                        .into(),
                ));
            }
        }
        let api_key = match supplied_key {
            Some(key) => self.cipher.encrypt(key)?,
            None => {
                if !existing_key.is_empty()
                    && !crate::secret_store::SecretCipher::is_encrypted(&existing_key)
                {
                    self.cipher.encrypt(&existing_key)?
                } else {
                    existing_key
                }
            }
        };
        let models_json = serde_json::to_string(&models)?;
        let mut metadata: BTreeMap<String, ModelMetadata> =
            serde_json::from_str(&existing_metadata).unwrap_or_default();
        metadata.retain(|id, _| models.iter().any(|model| model == id));
        let metadata_json = serde_json::to_string(&metadata)?;

        {
            let conn = self.conn.lock().unwrap();
            conn.execute(
                "INSERT INTO model_connections
                 (id, name, provider, protocol, base_url, api_key, models_json, default_model_id, context_window, model_metadata_json, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                 ON CONFLICT(id) DO UPDATE SET
                   name = excluded.name,
                   provider = excluded.provider,
                   protocol = excluded.protocol,
                   base_url = excluded.base_url,
                   api_key = excluded.api_key,
                   models_json = excluded.models_json,
                   default_model_id = excluded.default_model_id,
                   context_window = excluded.context_window,
                   model_metadata_json = excluded.model_metadata_json,
                   updated_at = excluded.updated_at",
                params![
                    id,
                    name,
                    input.provider,
                    protocol,
                    base_url,
                    api_key,
                    models_json,
                    default_model_id,
                    input.context_window.map(|value| value as i64),
                    metadata_json,
                    created_at,
                    now_iso()
                ],
            )?;
        }
        self.model_connection(&id)
    }

    pub fn delete_model_connection(&self, id: &str) -> Result<(), AppError> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM model_connections WHERE id = ?1", params![id])?;
        let active: Option<String> = conn
            .query_row(
                "SELECT value FROM app_settings WHERE key = 'active_model'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        if active.as_deref() == Some(id) {
            let next: Option<String> = conn
                .query_row(
                    "SELECT id FROM model_connections ORDER BY created_at ASC LIMIT 1",
                    [],
                    |row| row.get(0),
                )
                .optional()?;
            conn.execute(
                "INSERT OR REPLACE INTO app_settings (key, value) VALUES ('active_model', ?1)",
                params![next.unwrap_or_default()],
            )?;
        }
        Ok(())
    }

    /// Stores one model's discovered metadata. Entries for models no longer in
    /// the connection are pruned so a removed ID cannot inherit stale limits.
    pub fn save_model_metadata(
        &self,
        connection_id: &str,
        model_id: &str,
        metadata: &ModelMetadata,
    ) -> Result<(), AppError> {
        let mut connection = self.model_connection(connection_id)?;
        if !connection.models.iter().any(|model| model == model_id) {
            return Err(AppError::Other(format!(
                "Model \"{model_id}\" is not part of connection \"{connection_id}\"."
            )));
        }
        connection
            .model_metadata
            .insert(model_id.to_string(), metadata.clone());
        connection
            .model_metadata
            .retain(|id, _| connection.models.iter().any(|model| model == id));
        let encoded = serde_json::to_string(&connection.model_metadata)?;
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE model_connections
             SET model_metadata_json = ?1, updated_at = ?2
             WHERE id = ?3",
            params![encoded, now_iso(), connection_id],
        )?;
        Ok(())
    }

    pub fn raw_api_key(&self, id: &str) -> Result<String, AppError> {
        let stored: String = {
            let conn = self.conn.lock().unwrap();
            conn.query_row(
                "SELECT api_key FROM model_connections WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or_default()
        };
        self.cipher.decrypt(&stored)
    }
}

fn normalize_json(value: &serde_json::Value) -> serde_json::Value {
    if value.as_object().is_some() {
        value.clone()
    } else {
        serde_json::json!({})
    }
}

/// `direct` is the default; `codemode` defers the tool schemas to scripts.
/// Anything else is a configuration error, never a silent reset.
fn normalize_mcp_exposure(value: Option<&str>) -> Result<String, AppError> {
    match value.map(str::trim).filter(|value| !value.is_empty()) {
        None | Some("direct") => Ok("direct".into()),
        Some("codemode") => Ok("codemode".into()),
        Some(other) => Err(AppError::Other(format!(
            "MCP exposure must be \"direct\" or \"codemode\", got {other:?}"
        ))),
    }
}

/// Rewrites one project's `enabled_skill_ids` against the owned stores.
///
/// `global:` and `project:` IDs survive only while their `SKILL.md` exists,
/// `repo:` IDs only while their canonical directory exists, and legacy
/// `skill-file:` IDs map to a repo ID only when they point into a
/// `.g-harness/skills/` store. Everything else is a stale dead reference.
fn rewrite_enabled_skill_ids(
    config_dir: &Path,
    project_id: &str,
    raw: &str,
) -> Result<String, AppError> {
    let ids: Vec<String> = serde_json::from_str(raw).unwrap_or_default();
    let mut kept: Vec<String> = Vec::new();
    for id in ids {
        if let Some(slug) = id.strip_prefix("global:") {
            if !slug.is_empty()
                && config_dir
                    .join("skills")
                    .join(slug)
                    .join("SKILL.md")
                    .is_file()
            {
                kept.push(id);
            }
        } else if let Some(rest) = id.strip_prefix("project:") {
            let Some((owner, slug)) = rest.split_once(':') else {
                continue;
            };
            if owner == project_id
                && !slug.is_empty()
                && config_dir
                    .join("projects")
                    .join(owner)
                    .join("skills")
                    .join(slug)
                    .join("SKILL.md")
                    .is_file()
            {
                kept.push(id);
            }
        } else if let Some(path) = id.strip_prefix("repo:") {
            if Path::new(path).is_dir() {
                kept.push(id);
            }
        } else if let Some(path) = id.strip_prefix("skill-file:") {
            if let Some(mapped) = repo_id_from_legacy_skill_file(path) {
                kept.push(mapped);
            }
        }
    }
    Ok(serde_json::to_string(&kept)?)
}

/// Maps an old `skill-file:<SKILL.md>` ID that lives in a repo store to the
/// current `repo:<canonical dir>` identity.
fn repo_id_from_legacy_skill_file(raw: &str) -> Option<String> {
    let path = Path::new(raw);
    let skill_dir = if path.is_dir() { path } else { path.parent()? };
    if !skill_dir.is_dir() {
        return None;
    }
    let canonical = std::fs::canonicalize(skill_dir).ok()?;
    let normalized = canonical.display().to_string().replace('\\', "/");
    if !normalized
        .to_ascii_lowercase()
        .contains("/.g-harness/skills/")
    {
        return None;
    }
    Some(format!("repo:{normalized}"))
}

fn build_fts_query(raw: &str) -> Option<String> {
    let tokens: Vec<String> = raw
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|part| !part.is_empty())
        .take(12)
        .map(|token| format!("\"{token}\"*"))
        .collect();
    if tokens.is_empty() {
        None
    } else {
        Some(tokens.join(" AND "))
    }
}

fn row_to_search_hit(row: &Row<'_>) -> rusqlite::Result<SearchHit> {
    Ok(SearchHit {
        message_id: row.get("message_id")?,
        session_id: row.get("session_id")?,
        session_title: row.get("session_title")?,
        project_id: row.get("project_id").ok(),
        role: row.get("role")?,
        snippet: row.get("snippet")?,
        created_at: row.get("created_at")?,
    })
}

fn row_to_session(row: &Row<'_>) -> rusqlite::Result<Session> {
    let mcp_ids: String = row.get("mcp_ids")?;
    Ok(Session {
        id: row.get("id")?,
        title: row.get("title")?,
        connection_id: row.get("connection_id")?,
        model_id: row.get("model_id")?,
        thinking_level: row.get("thinking_level")?,
        execution_mode: row.get("execution_mode")?,
        pinned: row.get::<_, i32>("pinned")? == 1,
        preview: row.get("preview")?,
        mcp_ids: serde_json::from_str(&mcp_ids).unwrap_or_default(),
        message_count: row.get::<_, i64>("message_count").unwrap_or(0),
        project_id: row.get("project_id").ok(),
        goal: row.get("goal").ok(),
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

fn parse_applied_report(
    message_id: &str,
    raw: &str,
) -> Result<crate::learn::ApplyReport, AppError> {
    serde_json::from_str(raw).map_err(|error| {
        AppError::Other(format!(
            "applied proposal report for message {message_id} is invalid: {error}"
        ))
    })
}

fn row_to_message(row: &Row<'_>) -> rusqlite::Result<ChatMessage> {
    let attachments: String = row.get("attachments")?;
    let timeline: String = row.get("timeline_json")?;
    let steps: String = row.get("steps_json")?;
    Ok(ChatMessage {
        id: row.get("id")?,
        session_id: row.get("session_id")?,
        role: row.get("role")?,
        content: row.get("content")?,
        thinking: row.get("thinking")?,
        tool_calls: Vec::new(),
        // A row written by an older build has no chronology: it degrades to the
        // tool calls it does have, which is exactly what it used to show.
        timeline: serde_json::from_str(&timeline).unwrap_or_default(),
        steps: serde_json::from_str(&steps).unwrap_or_default(),
        attachments: serde_json::from_str(&attachments).unwrap_or_default(),
        created_at: row.get("created_at")?,
        status: row.get("status")?,
    })
}

fn row_to_tool_call(row: &Row<'_>) -> rusqlite::Result<ToolCall> {
    let args: String = row.get("args")?;
    let result: Option<String> = row.get("result")?;
    Ok(ToolCall {
        id: row.get("id")?,
        server_id: row.get("server_id")?,
        server_name: row.get("server_name")?,
        tool_name: row.get("tool_name")?,
        args: serde_json::from_str(&args).unwrap_or(serde_json::Value::Null),
        result: result.and_then(|r| serde_json::from_str(&r).ok()),
        status: row.get("status")?,
        duration_ms: row.get("duration_ms")?,
        created_at: row.get("created_at")?,
    })
}

fn row_to_mcp(row: &Row<'_>) -> rusqlite::Result<McpServer> {
    let tools: String = row.get("tools")?;
    let args: String = row.get("args")?;
    let headers: String = row.get("headers")?;
    let env: String = row.get("env")?;
    Ok(McpServer {
        id: row.get("id")?,
        name: row.get("name")?,
        short_name: row.get("short_name")?,
        description: row.get("description")?,
        transport: row.get("transport")?,
        endpoint: row.get("endpoint")?,
        exposure: row
            .get::<_, Option<String>>("exposure")
            .ok()
            .flatten()
            .filter(|value| value == "direct" || value == "codemode")
            .unwrap_or_else(|| "direct".into()),
        tools: serde_json::from_str(&tools).unwrap_or_default(),
        command: row.get("command").ok(),
        args: serde_json::from_str(&args).unwrap_or_default(),
        headers: serde_json::from_str(&headers).unwrap_or_else(|_| serde_json::json!({})),
        env: serde_json::from_str(&env).unwrap_or_else(|_| serde_json::json!({})),
        enabled: row.get::<_, i32>("enabled")? == 1,
        requires_key: row.get::<_, i32>("requires_key")? == 1,
        status: row.get("status")?,
        status_detail: row.get("status_detail")?,
        latency_ms: row.get("latency_ms")?,
        last_checked_at: row.get("last_checked_at")?,
        badge: row.get("badge").ok(),
        category: row.get("category").ok(),
    })
}

fn row_to_session_usage(row: &Row<'_>) -> rusqlite::Result<SessionUsage> {
    Ok(SessionUsage {
        input_tokens: row.get::<_, i64>("input_tokens")?.max(0) as u64,
        output_tokens: row.get::<_, i64>("output_tokens")?.max(0) as u64,
        cache_read_tokens: row.get::<_, i64>("cache_read_tokens")?.max(0) as u64,
        cache_write_tokens: row.get::<_, i64>("cache_write_tokens")?.max(0) as u64,
        total_tokens: row.get::<_, i64>("total_tokens")?.max(0) as u64,
        total_cost: row.get("total_cost")?,
        context_window: row
            .get::<_, Option<i64>>("context_window")?
            .filter(|value| *value > 0)
            .map(|value| value as u64),
        compaction_reserve_tokens: row.get::<_, i64>("compaction_reserve_tokens")?.max(0) as u64,
        last_context_tokens: row
            .get::<_, Option<i64>>("last_context_tokens")?
            .filter(|value| *value > 0)
            .map(|value| value as u64),
        system_prompt_tokens: row.get::<_, i64>("system_prompt_tokens")?.max(0) as u64,
        skills_tokens: row.get::<_, i64>("skills_tokens")?.max(0) as u64,
        tools_tokens: row.get::<_, i64>("tools_tokens")?.max(0) as u64,
        turns: 0,
        tool_calls: 0,
        updated_at: row.get("updated_at")?,
    })
}

fn row_to_model_connection(row: &Row<'_>) -> rusqlite::Result<ModelConnection> {
    let raw_key: String = row.get("api_key")?;
    let models_json: String = row.get("models_json")?;
    let models = parse_model_ids(&models_json);
    let default_model_id: Option<String> = row
        .get("default_model_id")
        .ok()
        .filter(|value: &String| models.iter().any(|model| model == value))
        .or_else(|| models.first().cloned());
    Ok(ModelConnection {
        id: row.get("id")?,
        name: row.get("name")?,
        provider: row.get("provider")?,
        protocol: row.get("protocol")?,
        base_url: row.get("base_url")?,
        api_key: if raw_key.is_empty() {
            String::new()
        } else {
            security::mask_secret(&raw_key)
        },
        api_key_set: !raw_key.is_empty(),
        models,
        default_model_id,
        context_window: row
            .get::<_, Option<i64>>("context_window")
            .ok()
            .flatten()
            .filter(|value| *value > 0)
            .map(|value| value as u64),
        model_metadata: row
            .get::<_, String>("model_metadata_json")
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default(),
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

/// Projects store JSON arrays/objects as text. A malformed value is an error:
/// the app has no degraded mode in which a corrupt profile silently becomes
/// empty and changes the model-visible context.
fn parse_project_json<T: serde::de::DeserializeOwned>(
    field: &str,
    raw: &str,
) -> rusqlite::Result<T> {
    serde_json::from_str(raw).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("{field} is invalid JSON: {error}"),
            )),
        )
    })
}

fn row_to_project(row: &Row<'_>) -> rusqlite::Result<Project> {
    let folders: String = row.get("folders")?;
    let mcp_ids: String = row.get("mcp_ids")?;
    let enabled_skill_ids: String = row.get("enabled_skill_ids")?;
    let disabled_rule_files: String = row.get("disabled_rule_files")?;
    let builtin_overrides_json: String = row.get("builtin_overrides_json")?;
    Ok(Project {
        id: row.get("id")?,
        name: row.get("name")?,
        description: row.get("description")?,
        folders: serde_json::from_str(&folders).unwrap_or_default(),
        mcp_ids: serde_json::from_str(&mcp_ids).unwrap_or_default(),
        enabled_skill_ids: serde_json::from_str(&enabled_skill_ids).unwrap_or_default(),
        rules_markdown: row.get("rules_markdown")?,
        rules_token_budget: row.get::<_, i64>("rules_token_budget")? as u32,
        customizations_token_budget: row.get::<_, i64>("customizations_token_budget")? as u32,
        inherit_global_rules: row.get::<_, i64>("inherit_global_rules")? != 0,
        disabled_rule_files: parse_project_json("disabled_rule_files", &disabled_rule_files)?,
        default_connection_id: row.get("default_connection_id")?,
        default_model_id: row.get("default_model_id")?,
        default_thinking_level: row.get("default_thinking_level")?,
        default_execution_mode: row.get("default_execution_mode")?,
        builtin_overrides: parse_project_json("builtin_overrides_json", &builtin_overrides_json)?,
        sort_order: row.get::<_, i64>("sort_order")? as i32,
        chat_count: row.get::<_, i64>("chat_count").unwrap_or(0),
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

fn column_exists(conn: &rusqlite::Connection, table: &str, column: &str) -> bool {
    let Ok(mut stmt) = conn.prepare(&format!("PRAGMA table_info({table})")) else {
        return false;
    };
    let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>("name")) else {
        return false;
    };
    let names: Vec<String> = rows.filter_map(Result::ok).collect();
    names.iter().any(|name| name == column)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reset_hermetic_marker(db: &Db) {
        let conn = db.conn.lock().unwrap();
        conn.execute(
            "DELETE FROM app_settings WHERE key = ?1",
            rusqlite::params![HERMETIC_MIGRATION_KEY],
        )
        .expect("reset marker");
    }

    fn insert_mcp_row(db: &Db, id: &str, category: &str) {
        let conn = db.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO mcp_configs
             (id, name, short_name, description, transport, endpoint, category)
             VALUES (?1, ?1, ?1, ?1, 'stdio', 'node', ?2)",
            rusqlite::params![id, category],
        )
        .expect("insert mcp");
    }

    fn mcp_row_category(db: &Db, id: &str) -> Option<String> {
        let conn = db.conn.lock().unwrap();
        conn.query_row(
            "SELECT category FROM mcp_configs WHERE id = ?1",
            rusqlite::params![id],
            |row| row.get(0),
        )
        .optional()
        .expect("mcp row")
    }

    fn insert_project_row(db: &Db, id: &str, mcp_ids: &[&str], skill_ids: &[&str]) {
        let conn = db.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO projects
             (id, name, folders, mcp_ids, enabled_skill_ids, rules_markdown,
              rules_token_budget, customizations_token_budget, sort_order, created_at, updated_at)
             VALUES (?1, ?1, '[]', ?2, ?3, '', 20000, 20000, 0, ?4, ?4)",
            rusqlite::params![
                id,
                serde_json::to_string(mcp_ids).unwrap(),
                serde_json::to_string(skill_ids).unwrap(),
                now_iso()
            ],
        )
        .expect("insert project");
    }

    fn set_project_skill_ids(db: &Db, project_id: &str, ids: &[String]) {
        let conn = db.conn.lock().unwrap();
        conn.execute(
            "UPDATE projects SET enabled_skill_ids = ?2, updated_at = ?3 WHERE id = ?1",
            rusqlite::params![project_id, serde_json::to_string(ids).unwrap(), now_iso()],
        )
        .expect("set skill ids");
    }

    fn insert_session_with_mcp(db: &Db, mcp_ids: &[&str]) -> String {
        let owned: Vec<String> = mcp_ids.iter().map(|id| id.to_string()).collect();
        db.insert_session(&NewSession {
            title: "legacy",
            connection_id: "conn",
            model_id: "model",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &owned,
            project_id: None,
        })
        .expect("insert session")
        .id
    }

    fn table_column_count(db: &Db, table: &str) -> usize {
        let conn = db.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(&format!("PRAGMA table_info({table})"))
            .expect("table info");
        stmt.query_map([], |_| Ok(()))
            .expect("table columns")
            .count()
    }

    fn write_skill(dir: &Path) {
        std::fs::create_dir_all(dir).expect("skill dir");
        std::fs::write(dir.join("SKILL.md"), "---\nname: fixture\n---\n\nbody\n")
            .expect("skill file");
    }

    #[test]
    fn hermetic_migration_removes_external_mcp_and_skill_ids_once() {
        let db = Db::open_in_memory().expect("db");
        let config = db.config_dir().to_path_buf();

        insert_project_row(&db, "p1", &["legacy-1", "mcp-keep"], &[]);
        insert_mcp_row(&db, "legacy-1", "external");
        insert_mcp_row(&db, "mcp-keep", "external");
        let session_id = insert_session_with_mcp(&db, &["legacy-1", "mcp-keep", "missing"]);
        let legacy_only_session = insert_session_with_mcp(&db, &["legacy-1", "ghost"]);

        write_skill(&config.join("skills/keep"));
        write_skill(&config.join("projects/p1/skills/project-keep"));
        let repo_keep = config.join("repo/.g-harness/skills/repo-keep");
        write_skill(&repo_keep);
        let legacy_repo = config.join("repo/.g-harness/skills/legacy-mapped");
        write_skill(&legacy_repo);
        let foreign = config.join("foreign/.pi/agent/skills/home");
        write_skill(&foreign);

        let repo_keep_id = crate::skills::skill_id("repo", None, &repo_keep);
        let mapped_id = crate::skills::skill_id("repo", None, &legacy_repo);
        let skill_ids = vec![
            "global:keep".to_string(),
            "global:missing".to_string(),
            "project:p1:project-keep".to_string(),
            "project:p1:missing".to_string(),
            repo_keep_id.clone(),
            format!(
                "repo:{}",
                config
                    .join("absent")
                    .display()
                    .to_string()
                    .replace('\\', "/")
            ),
            format!("skill-file:{}", legacy_repo.join("SKILL.md").display()),
            format!("skill-file:{}", foreign.join("SKILL.md").display()),
            "skill-123".to_string(),
        ];
        set_project_skill_ids(&db, "p1", &skill_ids);

        // A legacy database still has the dead table, so the migration must drop it.
        db.conn
            .lock()
            .unwrap()
            .execute_batch("CREATE TABLE skills (id TEXT PRIMARY KEY)")
            .expect("legacy skills table");
        reset_hermetic_marker(&db);

        db.run_hermetic_isolation_v1().expect("migrate");

        assert_eq!(mcp_row_category(&db, "legacy-1"), None);
        assert_eq!(
            mcp_row_category(&db, "mcp-keep").as_deref(),
            Some("managed")
        );
        assert!(db.mcp_server("legacy-1").is_err());
        assert_eq!(
            db.mcp_server("mcp-keep").unwrap().category.as_deref(),
            Some("managed")
        );
        assert_eq!(db.project("p1").unwrap().mcp_ids, vec!["mcp-keep"]);
        assert_eq!(
            db.get_session(&session_id).unwrap().mcp_ids,
            vec!["mcp-keep"]
        );
        assert!(db
            .get_session(&legacy_only_session)
            .unwrap()
            .mcp_ids
            .is_empty());
        assert_eq!(
            db.project("p1").unwrap().enabled_skill_ids,
            vec![
                "global:keep".to_string(),
                "project:p1:project-keep".to_string(),
                repo_keep_id,
                mapped_id,
            ]
        );
        assert_eq!(
            db.get_setting("global_enabled_skill_ids")
                .unwrap()
                .as_deref(),
            Some("[]")
        );
        assert_eq!(
            db.get_setting(HERMETIC_MIGRATION_KEY).unwrap().as_deref(),
            Some("1")
        );
        assert_eq!(table_column_count(&db, "skills"), 0);

        // The guard makes a second run a no-op.
        db.run_hermetic_isolation_v1().expect("idempotent");
        assert_eq!(db.project("p1").unwrap().enabled_skill_ids.len(), 4);
        assert_eq!(db.project("p1").unwrap().mcp_ids, vec!["mcp-keep"]);
    }

    #[test]
    fn hermetic_migration_runs_for_disk_databases() {
        let dir = std::env::temp_dir().join(format!("gh-db-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("g-harness.db");
        {
            let db = Db::open(&path).expect("open");
            reset_hermetic_marker(&db);
            insert_mcp_row(&db, "legacy-disk", "external");
        }

        let db = Db::open(&path).expect("reopen");
        assert_eq!(mcp_row_category(&db, "legacy-disk"), None);
        assert!(db.mcp_server("legacy-disk").is_err());
        assert_eq!(
            db.get_setting(HERMETIC_MIGRATION_KEY).unwrap().as_deref(),
            Some("1")
        );
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_finished_turn_keeps_its_timeline_and_its_checklist() {
        // The chronology has to survive a reload and a chat switch: it is read
        // back from the same row the answer lives on, not kept in memory.
        let db = Db::open_in_memory().expect("db");
        let session = db
            .insert_session(&NewSession {
                title: "Timeline",
                connection_id: "c",
                model_id: "m",
                thinking_level: "medium",
                execution_mode: "smart",
                mcp_ids: &[],
                project_id: None,
            })
            .expect("session");
        let assistant = db
            .insert_message(&session.id, "assistant", "", None, &[], "streaming")
            .expect("assistant");
        let steps = vec![
            PlanStep {
                title: "Read the contract".into(),
                status: "done".into(),
            },
            PlanStep {
                title: "Fix the bridge".into(),
                status: "in_progress".into(),
            },
        ];
        let timeline = vec![
            TimelineSegment::note("I will inspect the file first.".into(), 1),
            TimelineSegment::thought("header is valid".into(), 1, Some(1_200)),
            TimelineSegment::note("Now the tests.".into(), 2),
        ];

        db.set_message_steps(&assistant.id, &steps).expect("steps");
        db.update_message(
            &assistant.id,
            MessageWrite {
                content: "The file is valid.",
                thinking: Some("checked the header"),
                status: "done",
                timeline: &timeline,
            },
        )
        .expect("settle");

        let read = db
            .messages(&session.id)
            .expect("messages")
            .into_iter()
            .rfind(|message| message.role == "assistant")
            .expect("assistant row");
        assert_eq!(read.content, "The file is valid.");
        assert_eq!(read.timeline, timeline);
        assert_eq!(read.steps, steps);
    }

    #[test]
    fn applied_proposals_persist_reports_and_reject_duplicate_message_ids() {
        let db = Db::open_in_memory().expect("db");
        let session = db
            .insert_session(&NewSession {
                title: "Applied",
                connection_id: "c",
                model_id: "m",
                thinking_level: "medium",
                execution_mode: "smart",
                mcp_ids: &[],
                project_id: None,
            })
            .expect("session");
        let other = db
            .insert_session(&NewSession {
                title: "Other",
                connection_id: "c",
                model_id: "m",
                thinking_level: "medium",
                execution_mode: "smart",
                mcp_ids: &[],
                project_id: None,
            })
            .expect("other session");
        let message = db
            .insert_message(&session.id, "assistant", "proposal", None, &[], "done")
            .expect("message");

        assert!(db
            .message_belongs_to_session(&message.id, &session.id)
            .expect("ownership"));
        assert!(!db
            .message_belongs_to_session(&message.id, &other.id)
            .expect("foreign ownership"));
        assert!(db.applied_proposals().expect("empty").is_empty());

        let report = r#"{"summary":"ok","applied":1,"items":[]}"#;
        db.record_applied_proposal(&message.id, &session.id, report)
            .expect("record");
        let stored = db
            .applied_proposals_for_session(&session.id)
            .expect("session reports");
        assert_eq!(stored[&message.id].summary, "ok");
        assert_eq!(stored[&message.id].applied, 1);
        assert_eq!(db.applied_proposals().expect("all reports").len(), 1);

        let duplicate = db
            .record_applied_proposal(&message.id, &session.id, report)
            .expect_err("duplicate");
        assert_eq!(
            duplicate.to_string(),
            "This learning proposal was already applied"
        );
    }

    #[test]
    fn project_skill_enablement_writes_only_the_json_array() {
        let db = Db::open_in_memory().expect("db");
        insert_project_row(&db, "p1", &[], &[]);
        let id = "repo:C:/not-validated-here";

        db.set_project_skill_enabled("p1", id, true)
            .expect("enable");
        db.set_project_skill_enabled("p1", id, true)
            .expect("deduplicate");
        assert_eq!(
            db.project("p1").unwrap().enabled_skill_ids,
            vec![id.to_string()]
        );

        db.set_project_skill_enabled("p1", id, false)
            .expect("disable");
        assert!(db.project("p1").unwrap().enabled_skill_ids.is_empty());
        assert!(db.set_project_skill_enabled("missing", id, true).is_err());
    }

    #[test]
    fn global_skill_enablement_starts_empty_and_persists_a_json_array() {
        let db = Db::open_in_memory().expect("db");
        assert!(db.global_enabled_skill_ids().expect("empty").is_empty());

        db.set_global_skill_enabled("global:a", true)
            .expect("enable");
        db.set_global_skill_enabled("global:a", true)
            .expect("deduplicate");
        assert_eq!(db.global_enabled_skill_ids().unwrap(), vec!["global:a"]);
        assert_eq!(
            db.get_setting(GLOBAL_ENABLED_SKILL_IDS_KEY)
                .unwrap()
                .as_deref(),
            Some("[\"global:a\"]")
        );

        db.set_global_skill_enabled("global:a", false)
            .expect("disable");
        assert!(db.global_enabled_skill_ids().unwrap().is_empty());
        assert_eq!(
            db.get_setting(GLOBAL_ENABLED_SKILL_IDS_KEY)
                .unwrap()
                .as_deref(),
            Some("[]")
        );

        // Hand-edited corruption is an error, not a silent empty list.
        db.set_setting(GLOBAL_ENABLED_SKILL_IDS_KEY, "not json")
            .expect("raw");
        assert!(db.global_enabled_skill_ids().is_err());
    }

    #[test]
    fn managed_mcp_catalog_starts_empty_and_accepts_ui_servers() {
        let db = Db::open_in_memory().expect("db");
        assert!(db.mcp_servers().expect("servers").is_empty());
        let server = db
            .upsert_mcp_server(&McpServerInput {
                id: None,
                name: "Local tool".into(),
                transport: "stdio".into(),
                command: Some("node".into()),
                args: vec!["server.js".into()],
                url: None,
                env: serde_json::json!({ "TOKEN": "secret" }),
                headers: serde_json::json!({}),
                enabled: true,
                exposure: Some("codemode".into()),
            })
            .expect("server");
        assert_eq!(server.name, "Local tool");
        assert_eq!(server.exposure, "codemode");
        assert_eq!(server.category.as_deref(), Some("managed"));
        assert_eq!(server.command.as_deref(), Some("node"));
        assert_eq!(server.args, vec!["server.js".to_string()]);
        assert_eq!(db.mcp_servers().expect("servers").len(), 1);
        db.delete_mcp_server(&server.id).expect("delete");
        assert!(db.mcp_servers().expect("servers").is_empty());
        assert!(db.projects().expect("projects").is_empty());
        assert!(db.templates().expect("templates").is_empty());
        assert!(db.list_sessions(None, None).expect("sessions").is_empty());
    }

    #[test]
    fn mcp_exposure_defaults_to_direct_and_rejects_unknown_values() {
        let db = Db::open_in_memory().expect("db");
        let direct = db
            .upsert_mcp_server(&McpServerInput {
                id: None,
                name: "Direct".into(),
                transport: "stdio".into(),
                command: Some("node".into()),
                args: Vec::new(),
                url: None,
                env: serde_json::json!({}),
                headers: serde_json::json!({}),
                enabled: true,
                exposure: None,
            })
            .expect("default exposure");
        assert_eq!(direct.exposure, "direct");

        let error = db
            .upsert_mcp_server(&McpServerInput {
                id: None,
                name: "Bad".into(),
                transport: "stdio".into(),
                command: Some("node".into()),
                args: Vec::new(),
                url: None,
                env: serde_json::json!({}),
                headers: serde_json::json!({}),
                enabled: true,
                exposure: Some("deferred".into()),
            })
            .expect_err("unknown exposure");
        assert!(error.to_string().contains("codemode"), "{error}");
    }

    #[test]
    fn managed_mcp_reads_hide_external_rows_and_upsert_claims_them() {
        let db = Db::open_in_memory().expect("db");
        insert_mcp_row(&db, "legacy-claim", "external");

        assert!(db.mcp_servers().expect("servers").is_empty());
        assert!(db.mcp_server("legacy-claim").is_err());

        let claimed = db
            .upsert_mcp_server(&McpServerInput {
                id: Some("legacy-claim".into()),
                name: "Claimed".into(),
                transport: "stdio".into(),
                command: Some("node".into()),
                args: Vec::new(),
                url: None,
                env: serde_json::json!({}),
                headers: serde_json::json!({}),
                enabled: true,
                exposure: None,
            })
            .expect("claim");
        assert_eq!(claimed.exposure, "direct");
        assert_eq!(claimed.category.as_deref(), Some("managed"));
        assert_eq!(db.mcp_servers().expect("servers").len(), 1);
        assert_eq!(
            db.mcp_server("legacy-claim")
                .expect("claimed")
                .category
                .as_deref(),
            Some("managed")
        );
    }

    #[test]
    fn upsert_mcp_servers_persists_imported_fields() {
        let db = Db::open_in_memory().expect("db");
        let server = McpServer {
            id: "mcp-imported".into(),
            name: "Imported".into(),
            short_name: "imported".into(),
            description: "Imported server".into(),
            transport: "http".into(),
            endpoint: "https://example.test/mcp".into(),
            exposure: "codemode".into(),
            tools: vec!["lookup".into()],
            command: None,
            args: Vec::new(),
            headers: serde_json::json!({"Authorization": "Bearer token"}),
            env: serde_json::json!({}),
            enabled: true,
            requires_key: true,
            status: "unknown".into(),
            status_detail: None,
            latency_ms: None,
            last_checked_at: None,
            badge: Some("imported".into()),
            category: Some("managed".into()),
        };

        let saved = db
            .upsert_mcp_servers(std::slice::from_ref(&server))
            .expect("saved");
        assert_eq!(saved.len(), 1);
        let stored = db.mcp_server("mcp-imported").expect("stored");
        assert_eq!(stored.name, "Imported");
        assert_eq!(stored.short_name, "imported");
        assert_eq!(stored.description, "Imported server");
        assert_eq!(stored.transport, "http");
        assert_eq!(stored.endpoint, "https://example.test/mcp");
        assert_eq!(stored.exposure, "codemode");
        assert_eq!(stored.tools, vec!["lookup".to_string()]);
        assert_eq!(stored.headers["Authorization"], "Bearer token");
        assert!(stored.requires_key);
        assert!(stored.enabled);
        assert_eq!(stored.category.as_deref(), Some("managed"));

        // The same id replaces rather than duplicates, and stays managed even
        // when the caller passes a foreign category.
        let mut replacement = server.clone();
        replacement.name = "Replaced".into();
        replacement.category = Some("external".into());
        db.upsert_mcp_servers(&[replacement]).expect("replace");
        assert_eq!(db.mcp_servers().expect("servers").len(), 1);
        let stored = db.mcp_server("mcp-imported").expect("replaced");
        assert_eq!(stored.name, "Replaced");
        assert_eq!(stored.category.as_deref(), Some("managed"));
        assert!(db.projects().expect("projects").is_empty());
        assert!(db.list_sessions(None, None).expect("sessions").is_empty());
    }

    #[test]
    fn model_connections_start_empty_and_mask_keys() {
        let db = Db::open_in_memory().expect("db");
        assert!(db.model_connections().expect("connections").is_empty());

        let saved = db
            .upsert_model_connection(&ModelConnectionInput {
                id: None,
                name: "Custom API".into(),
                provider: "custom".into(),
                protocol: "openai-completions".into(),
                base_url: "https://example.test/v1".into(),
                api_key: Some("sk-secret-1234".into()),
                models: vec!["custom-model".into()],
                default_model_id: Some("custom-model".into()),
                context_window: Some(1_000_000),
            })
            .expect("connection");
        assert_eq!(saved.context_window, Some(1_000_000));
        assert_eq!(saved.api_key, "sk-…1234");
        assert!(saved.api_key_set);
        assert_eq!(saved.models, vec!["custom-model".to_string()]);
        assert_eq!(db.raw_api_key(&saved.id).expect("raw"), "sk-secret-1234");

        let updated = db
            .upsert_model_connection(&ModelConnectionInput {
                id: Some(saved.id.clone()),
                name: "Custom API".into(),
                provider: "custom".into(),
                protocol: "openai-completions".into(),
                base_url: "https://example.test/v1".into(),
                api_key: None,
                models: vec!["custom-model".into(), "custom-model-2".into()],
                default_model_id: Some("custom-model-2".into()),
                context_window: None,
            })
            .expect("update");
        assert_eq!(updated.default_model_id.as_deref(), Some("custom-model-2"));
        assert_eq!(updated.models.len(), 2);
        assert_eq!(db.raw_api_key(&saved.id).expect("raw"), "sk-secret-1234");

        db.delete_model_connection(&saved.id).expect("delete");
        assert!(db.model_connection(&saved.id).is_err());
    }

    #[test]
    fn native_connections_save_without_a_url_or_models_yet() {
        let db = Db::open_in_memory().expect("db");
        let saved = db
            .upsert_model_connection(&ModelConnectionInput {
                id: None,
                name: "DeepSeek".into(),
                provider: "deepseek".into(),
                protocol: "pi-native".into(),
                base_url: String::new(),
                api_key: Some("sk-test".into()),
                models: Vec::new(),
                default_model_id: None,
                context_window: None,
            })
            .expect("native connection");
        assert_eq!(saved.protocol, "pi-native");
        assert!(saved.base_url.is_empty());
        assert!(saved.models.is_empty());
        assert_eq!(saved.default_model_id, None);

        let cloud = db
            .upsert_model_connection(&ModelConnectionInput {
                id: None,
                name: "Ollama Cloud".into(),
                provider: "ollama-cloud".into(),
                protocol: "openai-completions".into(),
                base_url: "https://ignored.example".into(),
                api_key: Some("key".into()),
                models: vec!["deepseek-v41".into()],
                default_model_id: None,
                context_window: None,
            })
            .expect("cloud connection");
        assert_eq!(cloud.base_url, "https://ollama.com/v1");

        let error = db
            .upsert_model_connection(&ModelConnectionInput {
                id: None,
                name: "Bad".into(),
                provider: "custom".into(),
                protocol: "openai-completions".into(),
                base_url: "not-a-url".into(),
                api_key: None,
                models: vec!["m".into()],
                default_model_id: None,
                context_window: None,
            })
            .expect_err("custom URL is required");
        assert!(error.to_string().contains("Base URL"));

        let error = db
            .upsert_model_connection(&ModelConnectionInput {
                id: None,
                name: "Bad mode".into(),
                provider: "openai-codex".into(),
                protocol: "pi-native".into(),
                base_url: String::new(),
                api_key: Some("key".into()),
                models: Vec::new(),
                default_model_id: None,
                context_window: None,
            })
            .expect_err("protocol must match the provider");
        assert!(error.to_string().contains("Unknown provider"));
    }

    #[test]
    fn model_metadata_round_trips_and_prunes_removed_models() {
        let db = Db::open_in_memory().expect("db");
        let saved = db
            .upsert_model_connection(&ModelConnectionInput {
                id: None,
                name: "Local".into(),
                provider: "ollama".into(),
                protocol: "openai-completions".into(),
                base_url: "http://127.0.0.1:11434/v1".into(),
                api_key: None,
                models: vec!["model-a".into(), "model-b".into()],
                default_model_id: Some("model-a".into()),
                context_window: None,
            })
            .expect("connection");
        db.save_model_metadata(
            &saved.id,
            "model-a",
            &ModelMetadata {
                context_window: Some(1_048_576),
                max_tokens: Some(65_536),
                reasoning: Some(true),
                vision: Some(true),
                source: Some("ollama-api-show".into()),
                fetched_at: Some("2026-12-10T00:00:00Z".into()),
            },
        )
        .expect("metadata a");
        db.save_model_metadata(
            &saved.id,
            "model-b",
            &ModelMetadata {
                context_window: None,
                ..ModelMetadata::default()
            },
        )
        .expect("metadata b");

        let reloaded = db.model_connection(&saved.id).expect("reloaded");
        let metadata = reloaded.model_metadata.get("model-a").expect("model-a");
        assert_eq!(metadata.context_window, Some(1_048_576));
        assert_eq!(metadata.max_tokens, Some(65_536));
        assert_eq!(metadata.reasoning, Some(true));
        assert_eq!(metadata.vision, Some(true));
        assert_eq!(metadata.source.as_deref(), Some("ollama-api-show"));
        assert!(reloaded.model_metadata.contains_key("model-b"));

        db.upsert_model_connection(&ModelConnectionInput {
            id: Some(saved.id.clone()),
            name: "Local".into(),
            provider: "ollama".into(),
            protocol: "openai-completions".into(),
            base_url: "http://127.0.0.1:11434/v1".into(),
            api_key: None,
            models: vec!["model-a".into()],
            default_model_id: Some("model-a".into()),
            context_window: None,
        })
        .expect("prune");
        let pruned = db.model_connection(&saved.id).expect("pruned");
        assert!(pruned.model_metadata.contains_key("model-a"));
        assert!(!pruned.model_metadata.contains_key("model-b"));
    }

    #[test]
    fn usage_totals_accumulate_and_keep_the_latest_context() {
        let db = Db::open_in_memory().expect("db");
        let session = db
            .insert_session(&NewSession {
                title: "Usage",
                connection_id: "conn",
                model_id: "model",
                thinking_level: "medium",
                execution_mode: "smart",
                mcp_ids: &[],
                project_id: None,
            })
            .expect("session");

        db.update_usage_context(&session.id, None, 16384, 900, 120, 300)
            .expect("context");
        for context in [4000, 5200] {
            db.record_usage(
                &session.id,
                &UsageDelta {
                    input_tokens: 1000,
                    output_tokens: 200,
                    cache_read_tokens: 400,
                    cache_write_tokens: 50,
                    total_tokens: context,
                    total_cost: Some(0.01),
                    context_tokens: context,
                },
            )
            .expect("usage");
        }
        db.set_usage_context_window(&session.id, 1_000_000)
            .expect("window");

        let usage = db.session_usage(&session.id).expect("stored usage");
        assert_eq!(usage.input_tokens, 2000);
        assert_eq!(usage.output_tokens, 400);
        assert_eq!(usage.cache_read_tokens, 800);
        assert_eq!(usage.cache_write_tokens, 100);
        assert_eq!(usage.total_tokens, 9200);
        assert_eq!(usage.total_cost, Some(0.02));
        assert_eq!(usage.last_context_tokens, Some(5200));
        assert_eq!(usage.context_window, Some(1_000_000));
        assert_eq!(usage.compaction_reserve_tokens, 16384);
        assert_eq!(usage.system_prompt_tokens, 900);
        assert_eq!(usage.skills_tokens, 120);
        assert_eq!(usage.tools_tokens, 300);
    }

    #[test]
    fn stale_runs_are_interrupted_on_open() {
        let db = Db::open_in_memory().expect("db");
        let session = db
            .insert_session(&NewSession {
                title: "Stale",
                connection_id: "local-ollama",
                model_id: "qwen2.5-coder:7b",
                thinking_level: "medium",
                execution_mode: "smart",
                mcp_ids: &[],
                project_id: None,
            })
            .expect("session");
        let message = db
            .insert_message(&session.id, "assistant", "partial", None, &[], "streaming")
            .expect("message");
        let call = ToolCall {
            id: "stale-tool".into(),
            server_id: "external".into(),
            server_name: "External".into(),
            tool_name: "query".into(),
            args: serde_json::json!({}),
            result: None,
            status: "running".into(),
            duration_ms: None,
            created_at: now_iso(),
        };
        db.insert_tool_call(&message.id, &session.id, &call)
            .expect("tool");
        db.init().expect("reopen");
        let messages = db.messages(&session.id).expect("messages");
        assert_eq!(messages[0].status, "interrupted");
        assert_eq!(messages[0].tool_calls[0].status, "error");
    }

    #[test]
    fn session_lifecycle_is_persisted() {
        let db = Db::open_in_memory().expect("db");
        let session = db
            .insert_session(&NewSession {
                title: "Test chat",
                connection_id: "local-ollama",
                model_id: "qwen2.5-coder:7b",
                thinking_level: "medium",
                execution_mode: "smart",
                mcp_ids: &["external-test".into()],
                project_id: None,
            })
            .expect("session");
        assert_eq!(session.title, "Test chat");
        assert_eq!(session.message_count, 0);

        db.insert_message(&session.id, "user", "Hello", None, &[], "done")
            .expect("message");
        assert_eq!(db.messages(&session.id).expect("messages").len(), 1);

        db.set_pinned(&session.id, true).expect("pin");
        assert!(db.get_session(&session.id).expect("session").pinned);

        db.set_session_mcp(&session.id, &["external-test".into()])
            .expect("mcp");
        assert_eq!(
            db.get_session(&session.id).expect("session").mcp_ids,
            vec!["external-test".to_string()]
        );

        db.set_session_goal(&session.id, Some("Check weekly gaps"))
            .expect("goal");
        assert_eq!(
            db.get_session(&session.id)
                .expect("session")
                .goal
                .as_deref(),
            Some("Check weekly gaps")
        );
        db.set_session_goal(&session.id, None).expect("clear goal");
        assert!(db.get_session(&session.id).expect("session").goal.is_none());

        db.delete_session(&session.id).expect("delete");
        assert!(db.get_session(&session.id).is_err());
    }

    #[test]
    fn rename_session_trims_and_rejects_an_empty_title() {
        let db = Db::open_in_memory().expect("db");
        let session = db
            .insert_session(&NewSession {
                title: "Auto title",
                connection_id: "local-ollama",
                model_id: "qwen2.5-coder:7b",
                thinking_level: "medium",
                execution_mode: "smart",
                mcp_ids: &[],
                project_id: None,
            })
            .expect("session");

        db.set_session_title(&session.id, "  Weekly gaps  ")
            .expect("rename");
        assert_eq!(
            db.get_session(&session.id).expect("session").title,
            "Weekly gaps"
        );

        // An empty name must not blank a persisted chat or pretend to succeed.
        assert!(db.set_session_title(&session.id, "   ").is_err());
        assert_eq!(
            db.get_session(&session.id).expect("session").title,
            "Weekly gaps"
        );

        // A stale row id is an error, not a silent no-op.
        assert!(db.set_session_title("missing", "Name").is_err());
    }

    #[test]
    fn side_questions_stay_out_of_message_history() {
        let db = Db::open_in_memory().expect("db");
        let session = db
            .insert_session(&NewSession {
                title: "Chat",
                connection_id: "local-ollama",
                model_id: "qwen2.5-coder:7b",
                thinking_level: "medium",
                execution_mode: "smart",
                mcp_ids: &[],
                project_id: None,
            })
            .expect("session");
        let side = db
            .insert_side_question(
                &session.id,
                "What about the plan?",
                "Short answer",
                "local-ollama",
            )
            .expect("side");
        assert_eq!(side.session_id, session.id);
        assert_eq!(db.side_questions(&session.id).expect("side list").len(), 1);
        assert_eq!(db.messages(&session.id).expect("messages").len(), 0);
    }

    #[test]
    fn stores_pi_session_path_and_leaf() {
        let db = Db::open_in_memory().expect("db");
        let session = db
            .insert_session(&NewSession {
                title: "t",
                connection_id: "c",
                model_id: "m",
                thinking_level: "medium",
                execution_mode: "smart",
                mcp_ids: &[],
                project_id: None,
            })
            .expect("session");
        assert_eq!(db.message_count(&session.id).expect("count"), 0);
        let other = db
            .insert_session(&NewSession {
                title: "other",
                connection_id: "c",
                model_id: "m",
                thinking_level: "medium",
                execution_mode: "smart",
                mcp_ids: &[],
                project_id: None,
            })
            .expect("other session");
        db.insert_message(&session.id, "user", "hi", None, &[], "done")
            .expect("message");
        assert_eq!(db.message_count(&session.id).expect("count"), 1);
        assert_eq!(db.message_count(&other.id).expect("count"), 0);
        assert_eq!(db.pi_leaf_id(&session.id).expect("leaf"), None);
        db.set_pi_session(&session.id, Some("C:/rt/s.jsonl"))
            .expect("path");
        db.set_pi_leaf(&session.id, Some("a0b1c2d3")).expect("leaf");
        assert_eq!(
            db.pi_session_path(&session.id).expect("path").as_deref(),
            Some("C:/rt/s.jsonl")
        );
        assert_eq!(
            db.pi_leaf_id(&session.id).expect("leaf").as_deref(),
            Some("a0b1c2d3")
        );
        db.set_pi_leaf(&session.id, None).expect("clear");
        assert_eq!(db.pi_leaf_id(&session.id).expect("leaf"), None);
        db.set_pi_session(&session.id, None).expect("clear path");
        assert_eq!(db.pi_session_path(&session.id).expect("path"), None);
    }

    #[test]
    fn stores_first_kept_entry_id_and_defaults_it_for_old_rows() {
        let db = Db::open_in_memory().expect("db");
        let session = db
            .insert_session(&NewSession {
                title: "t",
                connection_id: "c",
                model_id: "m",
                thinking_level: "medium",
                execution_mode: "smart",
                mcp_ids: &[],
                project_id: None,
            })
            .expect("session");
        assert_eq!(db.first_kept_entry_id(&session.id).expect("defaults"), None);
        db.set_first_kept_entry_id(&session.id, "entry-7")
            .expect("entry");
        assert_eq!(
            db.first_kept_entry_id(&session.id).expect("entry"),
            Some("entry-7".to_string())
        );
    }

    #[test]
    fn warm_spare_setting_is_off_by_default_and_opt_in() {
        let db = Db::open_in_memory().expect("db");
        assert!(!db.pi_warm_spare_enabled().expect("default is off"));
        db.set_setting(crate::pi_pool::WARM_SPARE_SETTING, "0")
            .expect("set 0");
        assert!(!db.pi_warm_spare_enabled().expect("0 keeps it off"));
        db.set_setting(crate::pi_pool::WARM_SPARE_SETTING, "true")
            .expect("set true");
        assert!(db.pi_warm_spare_enabled().expect("true turns it on"));
    }

    #[test]
    fn only_a_finished_assistant_turn_counts_as_settled() {
        let db = Db::open_in_memory().expect("db");
        let session = db
            .insert_session(&NewSession {
                title: "t",
                connection_id: "c",
                model_id: "m",
                thinking_level: "medium",
                execution_mode: "smart",
                mcp_ids: &[],
                project_id: None,
            })
            .expect("session");
        assert!(!db.has_settled_turn(&session.id).expect("empty chat"));

        // A user row alone is not a turn.
        db.insert_message(&session.id, "user", "hi", None, &[], "done")
            .expect("user");
        assert!(!db.has_settled_turn(&session.id).expect("user only"));

        // The streaming placeholder of the first turn is not settled either:
        // pi may never have written anything to its session file.
        let assistant = db
            .insert_message(&session.id, "assistant", "", None, &[], "streaming")
            .expect("assistant");
        assert!(!db.has_settled_turn(&session.id).expect("streaming"));

        // A failed or stopped turn produced no replayable context.
        db.update_message(
            &assistant.id,
            MessageWrite {
                content: "boom",
                thinking: None,
                status: "error",
                timeline: &[],
            },
        )
        .expect("error row");
        assert!(!db.has_settled_turn(&session.id).expect("error"));

        db.update_message(
            &assistant.id,
            MessageWrite {
                content: "answer",
                thinking: None,
                status: "done",
                timeline: &[],
            },
        )
        .expect("done row");
        assert!(db.has_settled_turn(&session.id).expect("done"));

        // Another chat is judged on its own history.
        let other = db
            .insert_session(&NewSession {
                title: "other",
                connection_id: "c",
                model_id: "m",
                thinking_level: "medium",
                execution_mode: "smart",
                mcp_ids: &[],
                project_id: None,
            })
            .expect("other");
        assert!(!db.has_settled_turn(&other.id).expect("other chat"));
        assert_eq!(db.message_count(&session.id).expect("count"), 2);
    }

    #[test]
    fn masking_policy_round_trips_per_project() {
        let db = Db::open_in_memory().expect("db");
        assert_eq!(
            db.project_masking(None).expect("global default"),
            MaskingPolicy::default()
        );

        let masked = db
            .insert_project(&CreateProjectInput {
                name: "Masked".into(),
                description: String::new(),
                folders: Vec::new(),
                mcp_ids: Vec::new(),
            })
            .expect("project");
        let other = db
            .insert_project(&CreateProjectInput {
                name: "Other".into(),
                description: String::new(),
                folders: Vec::new(),
                mcp_ids: Vec::new(),
            })
            .expect("other project");
        assert_eq!(
            db.project_masking(Some(&masked.id)).expect("fresh project"),
            MaskingPolicy::default()
        );

        let policy = MaskingPolicy {
            secrets: false,
            email: true,
            phone: false,
            personal_id: true,
            reversible: true,
            smart_entities: false,
        };
        db.set_project_masking(&masked.id, &policy)
            .expect("save project policy");
        assert_eq!(
            db.project_masking(Some(&masked.id)).expect("read project"),
            policy
        );
        assert_eq!(
            db.project_masking(Some(&other.id)).expect("other project"),
            MaskingPolicy::default(),
            "a project policy must not leak into another project"
        );
        assert_eq!(
            db.project_masking(None).expect("global untouched"),
            MaskingPolicy::default(),
            "a project policy must not leak into the global setting"
        );

        db.set_setting(
            MASKING_SETTING,
            &serde_json::to_string(&policy).expect("policy json"),
        )
        .expect("save global");
        assert_eq!(db.project_masking(None).expect("global read"), policy);
        assert_eq!(
            db.project_masking(Some(&other.id))
                .expect("unoverridden project inherits global"),
            policy
        );
        // A partial document fills the missing categories from the defaults.
        db.set_setting(MASKING_SETTING, r#"{"personalId":true}"#)
            .expect("partial global");
        assert!(db.project_masking(None).expect("partial read").personal_id);
    }

    #[test]
    fn session_vault_persists_deduplicates_and_cascades_on_delete() {
        let db = Db::open_in_memory().expect("db");
        let session = db
            .insert_session(&NewSession {
                title: "Vault test",
                project_id: None,
                connection_id: "c1",
                model_id: "m1",
                thinking_level: "medium",
                execution_mode: "smart",
                mcp_ids: &[],
            })
            .expect("session");
        let entries = vec![
            crate::models::VaultEntry {
                session_id: session.id.clone(),
                token: "{{PERSON_1}}".into(),
                original: "Анна Соколова".into(),
                category: "PERSON".into(),
                source: "ner".into(),
                created_at: now_iso(),
            },
            crate::models::VaultEntry {
                session_id: session.id.clone(),
                token: "{{ORG_1}}".into(),
                original: "ООО «Волга-Трейд»".into(),
                category: "ORG".into(),
                source: "ner".into(),
                created_at: now_iso(),
            },
        ];
        db.insert_vault_entries(&entries).expect("insert");
        db.insert_vault_entries(&entries).expect("re-insert");
        let loaded = db.list_session_vault(&session.id).expect("list");
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].original, "Анна Соколова");

        db.remove_vault_entry(&session.id, "{{ORG_1}}")
            .expect("remove one");
        assert_eq!(db.list_session_vault(&session.id).expect("list").len(), 1);

        db.delete_session(&session.id).expect("delete session");
        assert!(db
            .list_session_vault(&session.id)
            .expect("empty")
            .is_empty());
    }

    #[test]
    fn malformed_masking_json_is_an_error() {
        let db = Db::open_in_memory().expect("db");
        let project = db
            .insert_project(&CreateProjectInput {
                name: "Broken".into(),
                description: String::new(),
                folders: Vec::new(),
                mcp_ids: Vec::new(),
            })
            .expect("project");

        // `MaskingPolicy.email` is a bool; a string is a malformed document.
        // A security setting must not degrade silently into the default.
        {
            let conn = db.conn.lock().unwrap();
            conn.execute(
                "UPDATE projects SET masking_json = ?2 WHERE id = ?1",
                params![project.id, r#"{"email":"yes"}"#],
            )
            .expect("write malformed project policy");
        }
        let error = db
            .project_masking(Some(&project.id))
            .expect_err("malformed project policy must be an error");
        let message = error.to_string();
        assert!(
            message.contains("project masking policy is invalid"),
            "{message}"
        );

        // The global setting goes through the same gate.
        db.set_setting(MASKING_SETTING, "{not json")
            .expect("write malformed global policy");
        let error = db
            .project_masking(None)
            .expect_err("malformed global policy must be an error");
        assert!(
            error
                .to_string()
                .contains("project masking policy is invalid"),
            "{error}"
        );
    }

    #[test]
    fn masking_policy_rejects_unknown_fields() {
        let db = Db::open_in_memory().expect("db");
        // A typo in a security setting used to fall back to the defaults for
        // the misspelled category; it must fail like any other malformed policy.
        db.set_setting(MASKING_SETTING, r#"{"personalID":true}"#)
            .expect("write typo");
        let error = db
            .project_masking(None)
            .expect_err("unknown global field must be an error");
        let message = error.to_string();
        assert!(
            message.contains("project masking policy is invalid"),
            "{message}"
        );
        assert!(message.contains("personalID"), "{message}");

        let project = db
            .insert_project(&CreateProjectInput {
                name: "Typo".into(),
                description: String::new(),
                folders: Vec::new(),
                mcp_ids: Vec::new(),
            })
            .expect("project");
        {
            let conn = db.conn.lock().unwrap();
            conn.execute(
                "UPDATE projects SET masking_json = ?2 WHERE id = ?1",
                params![project.id, r#"{"personalID":true}"#],
            )
            .expect("write typo project policy");
        }
        let error = db
            .project_masking(Some(&project.id))
            .expect_err("unknown project field must be an error");
        assert!(error.to_string().contains("personalID"), "{error}");
    }

    fn empty_project_update() -> UpdateProjectInput {
        serde_json::from_str("{}").expect("empty update input")
    }

    fn insert_profile_project(db: &Db, name: &str) -> Project {
        db.insert_project(&CreateProjectInput {
            name: name.into(),
            description: String::new(),
            folders: Vec::new(),
            mcp_ids: Vec::new(),
        })
        .expect("project")
    }

    #[test]
    fn project_profile_defaults_and_round_trip() {
        let db = Db::open_in_memory().expect("db");
        assert_eq!(db.global_rules_markdown().expect("unset rules"), "");

        let exact = "# Global rules\n\nKeep  this.\n";
        db.set_global_rules(exact).expect("set global rules");
        assert_eq!(db.global_rules_markdown().expect("stored rules"), exact);

        db.set_global_skill_enabled("global:seeded", true)
            .expect("seed global skill");
        let project = insert_profile_project(&db, "Profile");
        assert!(project.inherit_global_rules);
        assert!(project.disabled_rule_files.is_empty());
        assert!(project.builtin_overrides.is_empty());
        assert_eq!(project.enabled_skill_ids, vec!["global:seeded".to_string()]);
        assert_eq!(project.default_connection_id, None);
        assert_eq!(project.default_model_id, None);
        assert_eq!(project.default_thinking_level, None);
        assert_eq!(project.default_execution_mode, None);

        // Absent global enablement seeds an empty project list.
        db.set_global_skill_enabled("global:seeded", false)
            .expect("clear global skill");
        let unseeded = insert_profile_project(&db, "Unseeded");
        assert!(unseeded.enabled_skill_ids.is_empty());

        let overrides = std::collections::BTreeMap::from([
            ("search_sessions".to_string(), false),
            ("analyze_file".to_string(), true),
        ]);
        let updated = db
            .update_project(
                &project.id,
                &UpdateProjectInput {
                    inherit_global_rules: Some(false),
                    disabled_rule_files: Some(vec!["C:/rules/one.md".to_string()]),
                    default_connection_id: Some(Some("conn-1".to_string())),
                    default_model_id: Some(Some("model-1".to_string())),
                    default_thinking_level: Some(Some("high".to_string())),
                    default_execution_mode: Some(Some("auto".to_string())),
                    builtin_overrides: Some(overrides.clone()),
                    ..empty_project_update()
                },
            )
            .expect("update profile");
        assert!(!updated.inherit_global_rules);
        assert_eq!(
            updated.disabled_rule_files,
            vec!["C:/rules/one.md".to_string()]
        );
        assert_eq!(updated.builtin_overrides, overrides);
        assert_eq!(updated.default_connection_id.as_deref(), Some("conn-1"));
        assert_eq!(updated.default_model_id.as_deref(), Some("model-1"));
        assert_eq!(updated.default_thinking_level.as_deref(), Some("high"));
        assert_eq!(updated.default_execution_mode.as_deref(), Some("auto"));

        // An absent field is unchanged; an explicit null clears to "same as global".
        let cleared = db
            .update_project(
                &project.id,
                &UpdateProjectInput {
                    default_connection_id: Some(None),
                    default_thinking_level: Some(None),
                    ..empty_project_update()
                },
            )
            .expect("clear profile defaults");
        assert_eq!(cleared.default_connection_id, None);
        assert_eq!(cleared.default_thinking_level, None);
        assert_eq!(cleared.default_model_id.as_deref(), Some("model-1"));
        assert_eq!(cleared.default_execution_mode.as_deref(), Some("auto"));
    }

    #[test]
    fn ui_scale_defaults_round_trips_and_rejects_invalid_values() {
        let db = Db::open_in_memory().expect("db");
        assert_eq!(db.ui_scale().expect("default"), 1.0);

        assert_eq!(db.set_ui_scale(1.1).expect("set 1.1"), 1.1);
        assert_eq!(db.ui_scale().expect("stored 1.1"), 1.1);
        assert_eq!(
            db.get_setting(UI_SCALE_SETTING)
                .expect("raw setting")
                .as_deref(),
            Some("1.1")
        );

        for invalid in [0.84, 1.36, 1.333, 0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(
                db.set_ui_scale(invalid).is_err(),
                "{invalid} must be rejected"
            );
        }
        // A rejected write leaves the previous scale untouched.
        assert_eq!(db.ui_scale().expect("unchanged"), 1.1);

        assert_eq!(db.set_ui_scale(0.85).expect("min"), 0.85);
        assert_eq!(db.set_ui_scale(1.35).expect("max"), 1.35);
        assert_eq!(db.set_ui_scale(1.0).expect("reset"), 1.0);
    }

    #[test]
    fn ui_scale_rejects_a_corrupt_stored_value() {
        let db = Db::open_in_memory().expect("db");
        db.set_setting(UI_SCALE_SETTING, "1.36")
            .expect("seed out-of-range value");
        assert!(db.ui_scale().is_err());

        db.set_setting(UI_SCALE_SETTING, "not-a-number")
            .expect("seed malformed value");
        assert!(db.ui_scale().is_err());
    }

    #[test]
    fn ui_locale_defaults_round_trips_and_rejects_invalid_values() {
        let db = Db::open_in_memory().expect("db");
        assert_eq!(db.ui_locale().expect("default"), "en");

        assert_eq!(db.set_ui_locale("ru").expect("set ru"), "ru");
        assert_eq!(db.ui_locale().expect("stored ru"), "ru");
        assert_eq!(
            db.get_setting(UI_LOCALE_SETTING)
                .expect("raw setting")
                .as_deref(),
            Some("ru")
        );

        for invalid in ["", "de", "EN", "ru-RU"] {
            assert!(
                db.set_ui_locale(invalid).is_err(),
                "{invalid} must be rejected"
            );
        }
        assert_eq!(db.ui_locale().expect("unchanged"), "ru");

        assert_eq!(db.set_ui_locale("en").expect("set en"), "en");
        db.set_setting(UI_LOCALE_SETTING, "fr")
            .expect("seed corrupt value");
        assert!(db.ui_locale().is_err());
    }

    #[test]
    fn project_profile_rule_file_toggle_dedupes_paths() {
        let db = Db::open_in_memory().expect("db");
        let project = insert_profile_project(&db, "Rules");

        db.set_project_rule_file_disabled(&project.id, "C:/rules/a.md", true)
            .expect("disable a");
        db.set_project_rule_file_disabled(&project.id, "C:/rules/a.md", true)
            .expect("deduplicate a");
        assert_eq!(
            db.project(&project.id).unwrap().disabled_rule_files,
            vec!["C:/rules/a.md".to_string()]
        );

        db.set_project_rule_file_disabled(&project.id, "C:/rules/b.md", true)
            .expect("disable b");
        db.set_project_rule_file_disabled(&project.id, "C:/rules/a.md", false)
            .expect("re-enable a");
        assert_eq!(
            db.project(&project.id).unwrap().disabled_rule_files,
            vec!["C:/rules/b.md".to_string()]
        );
        assert!(db
            .set_project_rule_file_disabled("missing", "C:/rules/a.md", true)
            .is_err());

        db.set_project_inherit_global_rules(&project.id, false)
            .expect("stop inheriting");
        assert!(!db.project(&project.id).unwrap().inherit_global_rules);
        db.set_project_inherit_global_rules(&project.id, true)
            .expect("inherit again");
        assert!(db.project(&project.id).unwrap().inherit_global_rules);
        assert!(db
            .set_project_inherit_global_rules("missing", false)
            .is_err());
    }

    #[test]
    fn project_profile_invalid_json_is_an_error() {
        let db = Db::open_in_memory().expect("db");
        let project = insert_profile_project(&db, "Corrupt");

        {
            let conn = db.conn.lock().unwrap();
            conn.execute(
                "UPDATE projects SET disabled_rule_files = 'not json' WHERE id = ?1",
                params![project.id],
            )
            .expect("write corrupt rule files");
        }
        let error = db.project(&project.id).expect_err("corrupt rule files");
        assert!(
            error
                .to_string()
                .contains("disabled_rule_files is invalid JSON"),
            "{error}"
        );

        {
            let conn = db.conn.lock().unwrap();
            conn.execute(
                "UPDATE projects SET disabled_rule_files = '[]',
                    builtin_overrides_json = '{\"flag\":\"yes\"}' WHERE id = ?1",
                params![project.id],
            )
            .expect("write corrupt overrides");
        }
        let error = db.project(&project.id).expect_err("corrupt overrides");
        assert!(
            error
                .to_string()
                .contains("builtin_overrides_json is invalid JSON"),
            "{error}"
        );
    }

    #[test]
    fn project_profile_columns_are_added_to_old_databases() {
        let dir = std::env::temp_dir().join(format!("gh-profile-db-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("g-harness.db");
        {
            let conn = Connection::open(&path).expect("old db");
            conn.execute_batch(
                "CREATE TABLE projects (
                    id TEXT PRIMARY KEY,
                    name TEXT NOT NULL,
                    description TEXT NOT NULL DEFAULT '',
                    folders TEXT NOT NULL DEFAULT '[]',
                    mcp_ids TEXT NOT NULL DEFAULT '[]',
                    enabled_skill_ids TEXT NOT NULL DEFAULT '[]',
                    rules_markdown TEXT NOT NULL DEFAULT '',
                    rules_token_budget INTEGER NOT NULL DEFAULT 20000,
                    customizations_token_budget INTEGER NOT NULL DEFAULT 20000,
                    sort_order INTEGER NOT NULL DEFAULT 0,
                    created_at TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                );",
            )
            .expect("old projects schema");
        }

        let db = Db::open(&path).expect("migrate old db");
        let project = insert_profile_project(&db, "Migrated");
        assert!(project.inherit_global_rules);
        assert!(project.disabled_rule_files.is_empty());
        assert!(project.builtin_overrides.is_empty());
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn api_key_rejects_non_ascii_and_internal_whitespace() {
        let db = Db::open_in_memory().expect("db");
        for bad in ["sk-test→arrow", "sk-test with space", "sk-test\nline2"] {
            let err = db
                .upsert_model_connection(&ModelConnectionInput {
                    id: None,
                    name: "Ollama Cloud".into(),
                    provider: "ollama-cloud".into(),
                    protocol: "openai-completions".into(),
                    base_url: "https://ollama.com/v1".into(),
                    api_key: Some(bad.into()),
                    models: vec!["deepseek-v4.1-flash:1017".into()],
                    default_model_id: Some("deepseek-v4.1-flash:1017".into()),
                    context_window: None,
                })
                .expect_err("invalid api key must fail");
            assert!(
                err.to_string().contains("non-ASCII") || err.to_string().contains("spaces"),
                "{bad}: {err}"
            );
        }
    }

    #[test]
    fn audit_events_filtered_supports_kind_scope_and_cyrillic_query() {
        let db = Db::open_in_memory().expect("db");
        db.log_audit(Some("s1"), Some("p1"), "dlp_masked", "Клиент Ромашка")
            .expect("log 1");
        db.log_audit(Some("s2"), Some("p2"), "project_created", "Alpha")
            .expect("log 2");
        db.log_audit(Some("s1"), Some("p1"), "dlp_masked", "Телефон скрыт")
            .expect("log 3");

        let kinds = db.audit_event_kinds().expect("kinds");
        assert_eq!(kinds, vec!["dlp_masked", "project_created"]);

        let by_kind = db
            .audit_events_filtered(Some("dlp_masked"), None, None, None, 50)
            .expect("by kind");
        assert_eq!(by_kind.len(), 2);

        let by_cyrillic = db
            .audit_events_filtered(None, Some("ромашка"), None, None, 50)
            .expect("by cyrillic");
        assert_eq!(by_cyrillic.len(), 1);
        assert_eq!(by_cyrillic[0].session_id.as_deref(), Some("s1"));

        let by_scope = db
            .audit_events_filtered(None, None, Some("s2"), Some("p2"), 50)
            .expect("by scope");
        assert_eq!(by_scope.len(), 1);
        assert_eq!(by_scope[0].kind, "project_created");
    }

    #[test]
    fn fts5_search_indexes_cyrillic_english_syncs_updates_and_ignores_punctuation() {
        let db = Db::open_in_memory().expect("db");
        let proj = insert_profile_project(&db, "Финансы");
        let s1 = db
            .insert_session(&NewSession {
                title: "Отчет Q4",
                connection_id: "",
                model_id: "",
                thinking_level: "medium",
                execution_mode: "smart",
                mcp_ids: &[],
                project_id: Some(&proj.id),
            })
            .expect("s1");
        let s2 = db
            .insert_session(&NewSession {
                title: "Общий чат",
                connection_id: "",
                model_id: "",
                thinking_level: "medium",
                execution_mode: "smart",
                mcp_ids: &[],
                project_id: None,
            })
            .expect("s2");

        let m1 = db
            .insert_message(
                &s1.id,
                "user",
                "Подготовь сводку по логистике и налогам",
                None,
                &[],
                "done",
            )
            .expect("m1");
        db.insert_message(
            &s2.id,
            "assistant",
            "Revenue forecast and logistics check",
            None,
            &[],
            "done",
        )
        .expect("m2");

        // Prefix + Cyrillic case-insensitive match
        let cyr_hits = db
            .search_messages_fts("логист", None, 20)
            .expect("cyr hits");
        assert_eq!(cyr_hits.len(), 1);
        assert_eq!(cyr_hits[0].message_id, m1.id);
        assert!(cyr_hits[0].snippet.contains("[["));

        // Project filter + punctuation safety
        let proj_hits = db
            .search_messages_fts("forecast: \"logistics\" (check)", Some(&proj.id), 20)
            .expect("project filter");
        assert!(proj_hits.is_empty());
        assert!(db
            .search_messages_fts("!!! ??? \"\" ()", None, 20)
            .expect("punctuation only")
            .is_empty());

        // Trigger sync on update
        db.update_message(
            &m1.id,
            MessageWrite {
                content: "Обновленный документ по поставкам",
                thinking: None,
                timeline: &[],
                status: "done",
            },
        )
        .expect("update msg");
        assert!(db
            .search_messages_fts("логист", None, 20)
            .expect("old text removed")
            .is_empty());
        assert_eq!(
            db.search_messages_fts("постав", None, 20)
                .expect("new text indexed")
                .len(),
            1
        );

        // Trigger sync on delete_session
        db.delete_session(&s1.id).expect("delete session");
        assert!(db
            .search_messages_fts("постав", None, 20)
            .expect("deleted session cleaned")
            .is_empty());
    }

    #[test]
    fn fts5_backfills_messages_from_existing_database() {
        let dir = std::env::temp_dir().join(format!("gh-fts-backfill-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("g-harness.db");
        {
            let db = Db::open(&path).expect("open 1");
            let s = db
                .insert_session(&NewSession {
                    title: "Legacy",
                    connection_id: "",
                    model_id: "",
                    thinking_level: "medium",
                    execution_mode: "smart",
                    mcp_ids: &[],
                    project_id: None,
                })
                .expect("session");
            db.insert_message(
                &s.id,
                "user",
                "Старое сообщение для бэкфилла",
                None,
                &[],
                "done",
            )
            .expect("msg");
            let conn = db.conn.lock().unwrap();
            conn.execute_batch("DROP TRIGGER trg_messages_fts_ai; DROP TRIGGER trg_messages_fts_ad; DROP TRIGGER trg_messages_fts_au; DROP TABLE messages_fts;")
                .expect("simulate pre-fts db");
        }

        let reopened = Db::open(&path).expect("reopen with backfill");
        let hits = reopened
            .search_messages_fts("бэкфил", None, 10)
            .expect("backfilled search");
        assert_eq!(hits.len(), 1);
        drop(reopened);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn api_keys_and_vault_originals_are_encrypted_at_rest_and_migrated_on_open() {
        let dir = std::env::temp_dir().join(format!("gh-enc-db-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("g-harness.db");

        let conn_id;
        let sess_id;
        {
            let db = Db::open(&path).expect("open 1");
            let conn = db
                .upsert_model_connection(&ModelConnectionInput {
                    id: None,
                    name: "OpenAI".into(),
                    provider: "openai".into(),
                    protocol: "openai-responses".into(),
                    base_url: "https://api.openai.com/v1".into(),
                    api_key: Some("sk-plain-value-9876".into()),
                    models: vec!["gpt-4.1".into()],
                    default_model_id: Some("gpt-4.1".into()),
                    context_window: None,
                })
                .expect("upsert");
            assert_eq!(conn.api_key, "sk-…9876");
            conn_id = conn.id.clone();

            let s = db
                .insert_session(&NewSession {
                    title: "Vault enc",
                    connection_id: &conn_id,
                    model_id: "gpt-4.1",
                    thinking_level: "medium",
                    execution_mode: "smart",
                    mcp_ids: &[],
                    project_id: None,
                })
                .expect("session");
            sess_id = s.id.clone();
            db.insert_vault_entries(&[VaultEntry {
                session_id: sess_id.clone(),
                token: "{{CLIENT_1}}".into(),
                original: "ООО Секретный Клиент".into(),
                category: "CLIENT".into(),
                source: "manual".into(),
                created_at: now_iso(),
            }])
            .expect("insert vault");

            // Duplicate plaintext must still be deduplicated even with random nonces.
            db.insert_vault_entries(&[VaultEntry {
                session_id: sess_id.clone(),
                token: "{{CLIENT_2}}".into(),
                original: "ООО Секретный Клиент".into(),
                category: "CLIENT".into(),
                source: "manual".into(),
                created_at: now_iso(),
            }])
            .expect("dedupe vault");
            assert_eq!(db.list_session_vault(&sess_id).expect("vault").len(), 1);

            // Simulate a legacy plaintext row before migration.
            let raw_conn = db.conn.lock().unwrap();
            let stored_key: String = raw_conn
                .query_row(
                    "SELECT api_key FROM model_connections WHERE id = ?1",
                    params![conn_id],
                    |row| row.get(0),
                )
                .expect("raw stored key");
            assert!(stored_key.starts_with(crate::secret_store::ENC_PREFIX));
            assert!(!stored_key.contains("sk-plain-value-9876"));

            let stored_orig: String = raw_conn
                .query_row(
                    "SELECT original FROM session_vault WHERE session_id = ?1",
                    params![sess_id],
                    |row| row.get(0),
                )
                .expect("raw stored orig");
            assert!(stored_orig.starts_with(crate::secret_store::ENC_PREFIX));
            assert!(!stored_orig.contains("ООО Секретный Клиент"));

            raw_conn
                .execute(
                    "UPDATE model_connections SET api_key = 'sk-legacy-plain-1111' WHERE id = ?1",
                    params![conn_id],
                )
                .expect("legacy key");
            raw_conn
                .execute(
                    "UPDATE session_vault SET original = 'Legacy Secret Co' WHERE session_id = ?1",
                    params![sess_id],
                )
                .expect("legacy vault");
        }

        let reopened = Db::open(&path).expect("reopen migrates plaintext");
        assert_eq!(
            reopened.raw_api_key(&conn_id).expect("raw"),
            "sk-legacy-plain-1111"
        );
        let vault = reopened.list_session_vault(&sess_id).expect("vault");
        assert_eq!(vault[0].original, "Legacy Secret Co");

        let raw_conn = reopened.conn.lock().unwrap();
        let migrated_key: String = raw_conn
            .query_row(
                "SELECT api_key FROM model_connections WHERE id = ?1",
                params![conn_id],
                |row| row.get(0),
            )
            .expect("migrated key");
        assert!(migrated_key.starts_with(crate::secret_store::ENC_PREFIX));
        let migrated_orig: String = raw_conn
            .query_row(
                "SELECT original FROM session_vault WHERE session_id = ?1",
                params![sess_id],
                |row| row.get(0),
            )
            .expect("migrated orig");
        assert!(migrated_orig.starts_with(crate::secret_store::ENC_PREFIX));

        drop(raw_conn);
        drop(reopened);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn proxy_config_validates_urls_and_ca_bundle_and_round_trips() {
        let dir = std::env::temp_dir().join(format!("gh-proxy-db-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let ca = dir.join("corp-ca.pem");
        std::fs::write(
            &ca,
            "-----BEGIN CERTIFICATE-----\nMII\n-----END CERTIFICATE-----\n",
        )
        .expect("ca");

        let db = Db::open(&dir.join("g-harness.db")).expect("open");
        assert_eq!(
            db.get_proxy_config().expect("default"),
            ProxyConfig::default()
        );

        let bad_url = db.set_proxy_config(&ProxyConfig {
            http_proxy: "ftp://bad-proxy:8080".into(),
            ..ProxyConfig::default()
        });
        assert!(bad_url.is_err());

        let bad_ca = db.set_proxy_config(&ProxyConfig {
            ca_bundle_path: dir.join("missing.pem").display().to_string(),
            ..ProxyConfig::default()
        });
        assert!(bad_ca.is_err());

        let saved = db
            .set_proxy_config(&ProxyConfig {
                http_proxy: "http://proxy.corp:8080".into(),
                https_proxy: "http://proxy.corp:8443".into(),
                no_proxy: ".corp.local, 10.0.0.0/8".into(),
                ca_bundle_path: ca.display().to_string(),
            })
            .expect("save valid proxy");
        assert_eq!(db.get_proxy_config().expect("reload"), saved);

        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn fork_truncate_checkpoints_and_usage_analytics_work_end_to_end() {
        let db = Db::open_in_memory().expect("db");
        let proj = insert_profile_project(&db, "Product");
        let s = db
            .insert_session(&NewSession {
                title: "Main Thread",
                connection_id: "c1",
                model_id: "gpt-4.1",
                thinking_level: "medium",
                execution_mode: "smart",
                mcp_ids: &[],
                project_id: Some(&proj.id),
            })
            .expect("session");
        let m1 = db
            .insert_message(&s.id, "user", "First prompt", None, &[], "done")
            .expect("m1");
        let m2 = db
            .insert_message(&s.id, "assistant", "First reply", None, &[], "done")
            .expect("m2");
        let m3 = db
            .insert_message(&s.id, "user", "Second prompt", None, &[], "done")
            .expect("m3");
        db.insert_vault_entries(&[VaultEntry {
            session_id: s.id.clone(),
            token: "{{CLIENT_1}}".into(),
            original: "Acme Corp".into(),
            category: "CLIENT".into(),
            source: "manual".into(),
            created_at: now_iso(),
        }])
        .expect("vault");

        let forked = db.fork_session(&s.id, &m2.id).expect("fork");
        assert_eq!(forked.title, "Main Thread (branch)");
        assert_eq!(db.messages(&forked.id).expect("fork msgs").len(), 2);
        assert_eq!(
            db.list_session_vault(&forked.id).expect("fork vault").len(),
            1
        );

        let removed = db
            .truncate_session_from_message(&s.id, &m3.id)
            .expect("truncate");
        assert_eq!(removed, 1);
        let remaining = db.messages(&s.id).expect("remaining");
        assert_eq!(remaining.len(), 2);
        assert_eq!(remaining[0].id, m1.id);

        let cp = crate::checkpoints::TurnCheckpoint {
            id: "cp-1".into(),
            session_id: s.id.clone(),
            message_id: m2.id.clone(),
            created_at: now_iso(),
            files: vec![crate::checkpoints::FileChange {
                path: "C:/proj/a.txt".into(),
                existed_before: true,
                before_content: Some("old".into()),
                after_content: Some("new".into()),
                diff: "-old\n+new".into(),
            }],
        };
        db.insert_turn_checkpoint(&cp).expect("insert cp");
        assert_eq!(
            db.list_session_checkpoints(&s.id).expect("list cp").len(),
            1
        );
        assert_eq!(
            db.get_turn_checkpoint("cp-1").expect("get cp").message_id,
            m2.id
        );

        assert!(!db.get_desktop_notifications().expect("notif default"));
        assert!(db.set_desktop_notifications(true).expect("notif set"));
        assert!(db.get_desktop_notifications().expect("notif get"));

        assert_eq!(
            db.set_monthly_budget(Some(25.5)).expect("budget"),
            Some(25.5)
        );
        assert!(db.set_monthly_budget(Some(-1.0)).is_err());

        db.record_usage(
            &s.id,
            &UsageDelta {
                input_tokens: 100,
                output_tokens: 50,
                cache_read_tokens: 0,
                cache_write_tokens: 0,
                total_tokens: 150,
                total_cost: Some(0.42),
                context_tokens: 150,
            },
        )
        .expect("usage");
        let analytics = db.usage_analytics().expect("analytics");
        assert_eq!(analytics.total_tokens, 150);
        assert!((analytics.total_cost - 0.42).abs() < 1e-6);
        assert_eq!(analytics.monthly_budget_usd, Some(25.5));
        assert_eq!(analytics.by_model[0].model_id, "gpt-4.1");
        assert_eq!(analytics.by_project[0].project_name, "Product");
    }
}

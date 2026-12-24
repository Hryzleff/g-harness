//! Canonical path allowlists handed to the pi permission extension.
//!
//! The extension is the enforcement point for every `read`, `grep`, `find`,
//! `ls`, `write` and `edit` call. This module decides which roots may ever be
//! in those lists. Runtime internals (`agent`, `sessions`, the SQLite database)
//! and their parent directories are never allowed, even when a project folder
//! would otherwise contain them.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::AppError;

pub const SANDBOX_FILE: &str = "sandbox.json";
pub const SANDBOX_FILE_ENV: &str = "PI_HARNESS_SANDBOX_FILE";
pub const SANDBOX_SCHEMA_VERSION: u32 = 2;

fn default_schema_version() -> u32 {
    SANDBOX_SCHEMA_VERSION
}

fn default_allow_bash() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityPreset {
    FeatureEngineer,
    AnalystReadOnly,
    RestrictedContractor,
    CiVerifier,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxPaths {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub execution_mode: String,
    pub write_roots: Vec<PathBuf>,
    pub read_roots: Vec<PathBuf>,
    #[serde(default)]
    pub read_only_roots: Vec<PathBuf>,
    pub allowed_files: Vec<PathBuf>,
    pub deny_roots: Vec<PathBuf>,
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub project_id: Option<String>,
    /// Tool scopes explicitly approved by the user for the remainder of this
    /// session in `smart` mode (e.g. `"writes"`, `"bash"`, `"mcp:<server>"`).
    /// Always cleared when switching to a stricter mode; path sandbox & denyRoots
    /// remain enforced regardless.
    #[serde(default)]
    pub approved_scopes: Vec<String>,
    /// Optional per-tool allowlist (exact names or prefix wildcards ending with
    /// `*`, e.g. `"mcp__harness_office__*"`). When `Some`, every tool call not
    /// matching an entry is denied fail-closed across every mode, including `auto`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_allowlist: Option<Vec<String>>,
    /// Hard kill-switch for shell execution (`bash`). When `false`, `bash` is
    /// denied even in `smart` or `auto` mode (required for untrusted profiles
    /// on hosts without full OS filesystem/network confinement).
    #[serde(default = "default_allow_bash")]
    pub allow_bash: bool,
    /// Optional RFC 3339 expiration timestamp for this capability envelope.
    /// Re-checked live on every tool call so warm pooled processes cannot
    /// outlive their granted TTL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
}

impl Default for SandboxPaths {
    fn default() -> Self {
        Self {
            schema_version: SANDBOX_SCHEMA_VERSION,
            execution_mode: String::new(),
            write_roots: Vec::new(),
            read_roots: Vec::new(),
            read_only_roots: Vec::new(),
            allowed_files: Vec::new(),
            deny_roots: Vec::new(),
            session_id: String::new(),
            project_id: None,
            approved_scopes: Vec::new(),
            tool_allowlist: None,
            allow_bash: true,
            expires_at: None,
        }
    }
}

/// Atomically updates only `executionMode` inside an existing `sandbox.json`.
/// Called when the user switches execution modes on a live session so the next
/// tool call takes the new mode immediately without dropping an active turn.
pub fn update_execution_mode(path: &Path, execution_mode: &str) -> Result<(), AppError> {
    if !path.is_file() {
        return Ok(());
    }
    let raw = std::fs::read_to_string(path)?;
    let mut current: SandboxPaths = serde_json::from_str(&raw)?;
    current.execution_mode = execution_mode.to_string();
    if execution_mode != "smart" {
        current.approved_scopes.clear();
    }
    current.write_file(path)
}

/// Atomically records an approved session scope in an existing `sandbox.json`
/// so subsequent tool calls in the same active turn skip duplicate prompts.
pub fn add_approved_scope(path: &Path, scope: &str) -> Result<(), AppError> {
    let trimmed = scope.trim();
    if trimmed.is_empty() || !path.is_file() {
        return Ok(());
    }
    let raw = std::fs::read_to_string(path)?;
    let mut current: SandboxPaths = serde_json::from_str(&raw)?;
    if !current.approved_scopes.iter().any(|s| s == trimmed) {
        current.approved_scopes.push(trimmed.to_string());
        current.write_file(path)?;
    }
    Ok(())
}

impl SandboxPaths {
    /// Reads and parses a live `sandbox.json` document from disk, failing closed
    /// when missing or malformed.
    pub fn read_file(path: &Path) -> Result<Self, AppError> {
        let raw = std::fs::read_to_string(path).map_err(|e| {
            AppError::Denied(format!("Sandbox unavailable ({}): {e}", path.display()))
        })?;
        serde_json::from_str(&raw)
            .map_err(|e| AppError::Denied(format!("Malformed sandbox.json: {e}")))
    }

    /// Atomically replaces the per-turn sandbox document the permission
    /// extension reads before every tool call. The live process keeps its env
    /// pointing at this file, so attachments added on a later turn need no
    /// respawn.
    pub fn write_file(&self, path: &Path) -> Result<(), AppError> {
        let json = serde_json::to_string(self)?;
        crate::skills::atomic_write(path, &json)
    }

    /// Environment overlay for one pi process: only the stable sandbox file
    /// path. The lists themselves are re-read from that file on every tool call.
    pub fn env_pairs(&self, sandbox_file: &Path) -> Vec<(String, String)> {
        vec![(
            SANDBOX_FILE_ENV.to_string(),
            sandbox_file.display().to_string(),
        )]
    }

    /// Returns an error if `expires_at` is set and either malformed or already in
    /// the past. Checked live before allowing tool or path operations.
    pub fn check_not_expired(&self) -> Result<(), AppError> {
        let Some(raw) = self.expires_at.as_deref().map(str::trim) else {
            return Ok(());
        };
        if raw.is_empty() {
            return Ok(());
        }
        let expiry = chrono::DateTime::parse_from_rfc3339(raw).map_err(|_| {
            AppError::Denied(format!(
                "Sandbox envelope has malformed expiresAt timestamp: {raw}"
            ))
        })?;
        if chrono::Utc::now() >= expiry.with_timezone(&chrono::Utc) {
            return Err(AppError::Denied(format!(
                "Sandbox capability envelope expired at {raw}"
            )));
        }
        Ok(())
    }

    /// Checks whether `tool_name` is permitted by this envelope's `expires_at`,
    /// `allow_bash`, and optional `tool_allowlist`.
    pub fn check_tool_allowed(&self, tool_name: &str) -> Result<(), AppError> {
        self.check_not_expired()?;
        if tool_name == "bash" && !self.allow_bash {
            return Err(AppError::Denied(
                "Sandbox capability envelope forbids bash execution".into(),
            ));
        }
        if let Some(allowlist) = &self.tool_allowlist {
            let allowed = allowlist
                .iter()
                .any(|pattern| tool_matches_pattern(tool_name, pattern));
            if !allowed {
                return Err(AppError::Denied(format!(
                    "Sandbox capability envelope denies tool: {tool_name}"
                )));
            }
        }
        Ok(())
    }

    /// Resolves `raw` via canonical target/ancestor containment and enforces
    /// `expires_at`, `deny_roots`, `readonly` mode, `write_roots`, `read_roots`,
    /// and `allowed_files` fail-closed.
    pub fn check_path(&self, raw: &str, writable: bool) -> Result<PathBuf, AppError> {
        self.check_not_expired()?;
        let target = canonical_target(raw)?;
        if self
            .deny_roots
            .iter()
            .any(|root| within_root(root, &target))
        {
            return Err(AppError::Denied(format!(
                "Sandbox denies runtime path: {raw}"
            )));
        }
        if writable {
            if self.execution_mode == "readonly" {
                return Err(AppError::Denied(
                    "Readonly mode blocks writing outside read-only permissions".into(),
                ));
            }
            if !self
                .write_roots
                .iter()
                .any(|root| within_root(root, &target))
            {
                return Err(AppError::Denied(format!(
                    "Sandbox denies write outside project/workspace: {raw}"
                )));
            }
        } else {
            let tk = path_key(&target);
            let allowed = self.allowed_files.iter().any(|f| {
                canonical_target(&f.to_string_lossy())
                    .map(|p| path_key(&p) == tk)
                    .unwrap_or(false)
            });
            if !allowed
                && !self
                    .read_roots
                    .iter()
                    .any(|root| within_root(root, &target))
            {
                return Err(AppError::Denied(format!(
                    "Sandbox denies read outside project/workspace: {raw}"
                )));
            }
        }
        Ok(target)
    }

    /// Mounts additional directories strictly as read-only (`read_roots` +
    /// `read_only_roots`, never `write_roots`), rejecting any directory that
    /// contains a forbidden runtime path.
    pub fn add_read_only_roots(&mut self, folders: &[String]) {
        let mut read_set: BTreeSet<PathBuf> = self.read_roots.iter().cloned().collect();
        let mut ro_set: BTreeSet<PathBuf> = self.read_only_roots.iter().cloned().collect();
        for folder in folders {
            let Some(path) = canonical(Path::new(folder)) else {
                continue;
            };
            if !path.is_dir() {
                continue;
            }
            if self
                .deny_roots
                .iter()
                .any(|denied| is_ancestor_or_same(&path, denied))
            {
                continue;
            }
            read_set.insert(path.clone());
            ro_set.insert(path);
        }
        self.read_roots = read_set.into_iter().collect();
        self.read_only_roots = ro_set.into_iter().collect();
    }

    /// Applies one of the 4 built-in capability presets cleanly, keeping
    /// path containment and `deny_roots` intact.
    pub fn apply_preset(&mut self, preset: CapabilityPreset) {
        match preset {
            CapabilityPreset::FeatureEngineer => {
                self.execution_mode = "smart".into();
                self.allow_bash = true;
                self.tool_allowlist = None;
            }
            CapabilityPreset::AnalystReadOnly => {
                self.execution_mode = "readonly".into();
                self.allow_bash = false;
                self.approved_scopes.clear();
                self.write_roots.clear();
                self.tool_allowlist = Some(vec![
                    "read".into(),
                    "grep".into(),
                    "find".into(),
                    "ls".into(),
                    "read_file".into(),
                    "list_files".into(),
                    "search_sessions".into(),
                    "inspect_document".into(),
                    "query_table".into(),
                    "mcp__harness_memory__search_sessions".into(),
                    "mcp__harness_office__inspect_document".into(),
                    "mcp__harness_office__query_table".into(),
                ]);
            }
            CapabilityPreset::RestrictedContractor => {
                self.execution_mode = "readonly".into();
                self.allow_bash = false;
                self.approved_scopes.clear();
                self.write_roots.clear();
                self.tool_allowlist = Some(vec![
                    "read".into(),
                    "grep".into(),
                    "find".into(),
                    "ls".into(),
                    "read_file".into(),
                    "list_files".into(),
                ]);
            }
            CapabilityPreset::CiVerifier => {
                self.execution_mode = "readonly".into();
                self.allow_bash = false;
                self.approved_scopes.clear();
                self.write_roots.clear();
                self.tool_allowlist = Some(vec![
                    "read".into(),
                    "grep".into(),
                    "find".into(),
                    "ls".into(),
                    "read_file".into(),
                    "list_files".into(),
                    "search_sessions".into(),
                    "mcp__harness_memory__search_sessions".into(),
                ]);
            }
        }
    }
}

pub(crate) fn tool_matches_pattern(tool_name: &str, pattern: &str) -> bool {
    let pattern = pattern.trim();
    if pattern.is_empty() {
        return false;
    }
    if pattern == "*" {
        return true;
    }
    if let Some(prefix) = pattern.strip_suffix('*') {
        tool_name.starts_with(prefix)
    } else {
        tool_name == pattern
    }
}

fn canonical_target(raw: &str) -> Result<PathBuf, AppError> {
    if raw.trim().is_empty() {
        return Err(AppError::Denied("Empty path is not allowed".into()));
    }
    let input = PathBuf::from(raw);
    let abs = if input.is_absolute() {
        input
    } else {
        std::env::current_dir()?.join(input)
    };
    if abs.exists() {
        return Ok(crate::os_sandbox::strip_verbatim_prefix(
            &std::fs::canonicalize(&abs)?,
        ));
    }
    // For new output files, canonicalize the nearest existing ancestor so a
    // symlinked parent cannot hide a traversal escape.
    let mut tail = Vec::new();
    let mut cur = abs;
    while !cur.exists() {
        let Some(name) = cur.file_name() else {
            break;
        };
        tail.push(name.to_os_string());
        let Some(parent) = cur.parent() else {
            break;
        };
        cur = parent.to_path_buf();
    }
    let mut base = if cur.exists() {
        crate::os_sandbox::strip_verbatim_prefix(&std::fs::canonicalize(&cur)?)
    } else {
        crate::os_sandbox::strip_verbatim_prefix(&cur)
    };
    for part in tail.into_iter().rev() {
        base.push(part);
    }
    Ok(base)
}

fn path_key(path: &Path) -> String {
    let s = crate::os_sandbox::strip_verbatim_prefix(path)
        .to_string_lossy()
        .to_string();
    if cfg!(windows) {
        s.to_lowercase()
    } else {
        s
    }
}

fn within_root(root: &Path, target: &Path) -> bool {
    let root_path =
        canonical_target(&root.to_string_lossy()).unwrap_or_else(|_| root.to_path_buf());
    let rk = path_key(&root_path);
    let tk = path_key(target);
    if tk == rk {
        return true;
    }
    let sep = std::path::MAIN_SEPARATOR;
    let prefix = if rk.ends_with(sep) {
        rk
    } else {
        format!("{rk}{sep}")
    };
    tk.starts_with(&prefix)
}

fn canonical(path: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(path).ok()
}

fn is_ancestor_or_same(ancestor: &Path, path: &Path) -> bool {
    path.starts_with(ancestor)
}

/// The runtime paths no tool may read or write. The database is a file, the
/// others are directories; `deny_roots` is used as a path prefix list. Covers
/// both current (`<runtime>/chats/<id>`) and legacy (`<runtime>/pi/<id>`) trees.
pub fn forbidden_roots(config_dir: &Path, runtime_dir: &Path, session_id: &str) -> Vec<PathBuf> {
    let session_root = crate::pi_pool::session_root(runtime_dir, session_id);
    let legacy_root = crate::pi_pool::legacy_session_root(runtime_dir, session_id);
    let config_root = canonical(config_dir).unwrap_or_else(|| config_dir.to_path_buf());
    let session_root = canonical(&session_root).unwrap_or(session_root);
    let legacy_root = canonical(&legacy_root).unwrap_or(legacy_root);
    vec![
        session_root.join("agent"),
        session_root.join("sessions"),
        legacy_root.join("agent"),
        legacy_root.join("sessions"),
        config_root.join("dlp"),
        config_root.join("g-harness.db"),
        config_root.join("g-harness.db-wal"),
        config_root.join("g-harness.db-shm"),
    ]
}

/// Builds the allowlists for one turn.
///
/// `write_roots` is the attached project folders plus the session workspace (only
/// the workspace when no project folder exists). `read_roots` adds the folders
/// of the active skills. `allowed_files` carries locally attached files that
/// live outside both. Any root that equals or contains a forbidden runtime path
/// is dropped before it can reach the extension.
pub fn build(
    config_dir: &Path,
    runtime_dir: &Path,
    session_id: &str,
    execution_mode: &str,
    project_folders: &[String],
    active_skill_files: &[PathBuf],
    attachments: &[String],
) -> Result<SandboxPaths, AppError> {
    let workspace = crate::pi_pool::session_workspace_dir(runtime_dir, session_id);
    std::fs::create_dir_all(&workspace)?;
    let workspace = canonical(&workspace)
        .ok_or_else(|| AppError::Other("Could not canonicalize the session workspace".into()))?;

    let deny_roots = forbidden_roots(config_dir, runtime_dir, session_id);

    let mut write_roots = BTreeSet::new();
    write_roots.insert(workspace.clone());
    for folder in project_folders {
        let Some(path) = canonical(Path::new(folder)) else {
            continue;
        };
        if !path.is_dir() {
            continue;
        }
        if deny_roots
            .iter()
            .any(|denied| is_ancestor_or_same(&path, denied))
        {
            // A project root that contains the agent dir, session files or the
            // database is never an allowlist: dropping it is the only safe move.
            continue;
        }
        write_roots.insert(path);
    }

    let mut read_roots: BTreeSet<PathBuf> = write_roots.iter().cloned().collect();
    for skill in active_skill_files {
        let Some(dir) = skill.parent() else {
            continue;
        };
        let Some(path) = canonical(dir) else {
            continue;
        };
        if deny_roots
            .iter()
            .any(|denied| is_ancestor_or_same(&path, denied))
        {
            continue;
        }
        read_roots.insert(path);
    }

    let mut allowed_files = BTreeSet::new();
    for attachment in attachments {
        let Some(path) = canonical(Path::new(attachment)) else {
            continue;
        };
        if !path.is_file() {
            continue;
        }
        if deny_roots
            .iter()
            .any(|denied| is_ancestor_or_same(&path, denied))
        {
            continue;
        }
        allowed_files.insert(path);
    }

    Ok(SandboxPaths {
        schema_version: SANDBOX_SCHEMA_VERSION,
        execution_mode: execution_mode.to_string(),
        write_roots: write_roots.into_iter().collect(),
        read_roots: read_roots.into_iter().collect(),
        read_only_roots: Vec::new(),
        allowed_files: allowed_files.into_iter().collect(),
        deny_roots,
        session_id: session_id.to_string(),
        project_id: None,
        approved_scopes: Vec::new(),
        tool_allowlist: None,
        allow_bash: true,
        expires_at: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!("gh-sandbox-{label}-{}", uuid::Uuid::new_v4()))
    }

    #[test]
    fn workspace_is_always_writable_and_runtime_dirs_are_never_allowed() {
        let config = temp_root("config");
        let runtime = config.join("runtime");
        let project = temp_root("project");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&runtime).unwrap();

        let paths = build(
            &config,
            &runtime,
            "sess-1",
            "smart",
            &[project.display().to_string()],
            &[],
            &[],
        )
        .unwrap();
        let workspace = std::fs::canonicalize(runtime.join("chats/sess-1/workspace")).unwrap();
        assert!(paths.write_roots.contains(&workspace));
        assert!(paths
            .write_roots
            .contains(&std::fs::canonicalize(&project).unwrap()));
        for denied in forbidden_roots(&config, &runtime, "sess-1") {
            assert!(
                !paths
                    .write_roots
                    .iter()
                    .chain(paths.read_roots.iter())
                    .any(|root| is_ancestor_or_same(root, &denied)),
                "allowlist must not contain {denied:?}"
            );
        }
        let _ = std::fs::remove_dir_all(config);
        let _ = std::fs::remove_dir_all(project);
    }

    #[test]
    fn a_project_folder_containing_runtime_is_rejected() {
        let config = temp_root("config");
        let runtime = config.join("runtime");
        std::fs::create_dir_all(&runtime).unwrap();
        let paths = build(
            &config,
            &runtime,
            "sess-1",
            "smart",
            &[config.display().to_string()],
            &[],
            &[],
        )
        .unwrap();
        let config = std::fs::canonicalize(&config).unwrap();
        assert!(
            !paths.write_roots.contains(&config),
            "the database parent must not become writable"
        );
        assert_eq!(paths.write_roots.len(), 1, "only the workspace remains");
        let _ = std::fs::remove_dir_all(config);
    }

    #[test]
    fn active_skill_dirs_are_readable_but_not_writable() {
        let config = temp_root("config");
        let runtime = config.join("runtime");
        let skill_dir = config.join("skills/review");
        std::fs::create_dir_all(&skill_dir).unwrap();
        std::fs::write(skill_dir.join("SKILL.md"), "review body").unwrap();

        let paths = build(
            &config,
            &runtime,
            "sess-1",
            "smart",
            &[],
            &[skill_dir.join("SKILL.md")],
            &[],
        )
        .unwrap();
        let skill_dir = std::fs::canonicalize(skill_dir).unwrap();
        assert!(paths.read_roots.contains(&skill_dir));
        assert!(!paths.write_roots.contains(&skill_dir));
        let _ = std::fs::remove_dir_all(config);
    }

    #[test]
    fn sandbox_file_round_trips_and_env_points_to_it() {
        let paths = SandboxPaths {
            execution_mode: "smart".into(),
            write_roots: vec![PathBuf::from("C:/work")],
            read_roots: vec![PathBuf::from("C:/work"), PathBuf::from("C:/skills/x")],
            allowed_files: vec![PathBuf::from("C:/tmp/a.csv")],
            deny_roots: vec![PathBuf::from("C:/cfg/runtime/pi/s/agent")],
            ..SandboxPaths::default()
        };
        let file = temp_root("file").join("agent/sandbox.json");
        paths.write_file(&file).expect("sandbox file");
        let value: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(value["executionMode"], "smart");
        assert_eq!(value["writeRoots"][0], "C:/work");
        assert_eq!(value["readRoots"][1], "C:/skills/x");
        assert_eq!(value["allowedFiles"][0], "C:/tmp/a.csv");
        assert_eq!(value["denyRoots"][0], "C:/cfg/runtime/pi/s/agent");

        update_execution_mode(&file, "auto").expect("update mode");
        let updated: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(updated["executionMode"], "auto");
        assert_eq!(updated["writeRoots"][0], "C:/work");

        let env: std::collections::HashMap<_, _> = paths.env_pairs(&file).into_iter().collect();
        assert_eq!(env[SANDBOX_FILE_ENV], file.display().to_string());
        let _ = std::fs::remove_dir_all(file.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn sqlite_sidecars_are_forbidden_too() {
        let config = temp_root("cfg");
        let runtime = temp_root("rt");
        let forbidden = forbidden_roots(&config, &runtime, "sess");
        let names: Vec<String> = forbidden
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().to_string())
            .collect();
        assert!(names.iter().any(|name| name == "g-harness.db"));
        assert!(names.iter().any(|name| name == "g-harness.db-wal"));
        assert!(names.iter().any(|name| name == "g-harness.db-shm"));
    }

    #[test]
    fn capability_envelope_enforces_ro_roots_tool_allowlist_bash_gate_and_ttl() {
        let config = temp_root("env-cfg");
        let runtime = config.join("runtime");
        let project = temp_root("env-proj");
        let docs = temp_root("env-docs");
        std::fs::create_dir_all(&runtime).unwrap();
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&docs).unwrap();
        let doc_file = docs.join("policy.md");
        std::fs::write(&doc_file, "read-only policy\n").unwrap();

        let mut paths = build(
            &config,
            &runtime,
            "sess-env",
            "auto",
            &[project.display().to_string()],
            &[],
            &[],
        )
        .unwrap();
        paths.add_read_only_roots(&[docs.display().to_string(), config.display().to_string()]);
        let canon_docs = std::fs::canonicalize(&docs).unwrap();
        assert!(paths.read_only_roots.contains(&canon_docs));
        assert!(paths.read_roots.contains(&canon_docs));
        assert!(!paths.write_roots.contains(&canon_docs));
        // Forbidden runtime parent was rejected from read_only_roots too.
        assert!(!paths
            .read_only_roots
            .contains(&std::fs::canonicalize(&config).unwrap()));

        // Read allowed, write denied on read-only mount even in `auto` mode.
        assert!(paths.check_path(&doc_file.to_string_lossy(), false).is_ok());
        assert!(paths.check_path(&doc_file.to_string_lossy(), true).is_err());

        // Presets & wildcard tool allowlist + hard bash kill-switch.
        paths.apply_preset(CapabilityPreset::RestrictedContractor);
        assert_eq!(paths.execution_mode, "readonly");
        assert!(!paths.allow_bash);
        assert!(paths.write_roots.is_empty());
        assert!(paths.check_tool_allowed("read").is_ok());
        assert!(paths.check_tool_allowed("bash").is_err());
        assert!(paths.check_tool_allowed("write").is_err());

        paths.tool_allowlist = Some(vec!["mcp__harness_office__*".into(), "read".into()]);
        assert!(paths
            .check_tool_allowed("mcp__harness_office__inspect_document")
            .is_ok());
        assert!(paths.check_tool_allowed("mcp__other__delete_all").is_err());

        // Live TTL check fails closed when expired or malformed.
        paths.expires_at = Some("2099-01-01T00:00:00Z".into());
        assert!(paths.check_tool_allowed("read").is_ok());
        paths.expires_at = Some("2020-01-01T00:00:00Z".into());
        assert!(paths.check_tool_allowed("read").is_err());
        assert!(paths
            .check_path(&doc_file.to_string_lossy(), false)
            .is_err());
        paths.expires_at = Some("not-a-timestamp".into());
        assert!(paths.check_tool_allowed("read").is_err());

        let _ = std::fs::remove_dir_all(config);
        let _ = std::fs::remove_dir_all(project);
        let _ = std::fs::remove_dir_all(docs);
    }
}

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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxPaths {
    pub execution_mode: String,
    pub write_roots: Vec<PathBuf>,
    pub read_roots: Vec<PathBuf>,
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
        execution_mode: execution_mode.to_string(),
        write_roots: write_roots.into_iter().collect(),
        read_roots: read_roots.into_iter().collect(),
        allowed_files: allowed_files.into_iter().collect(),
        deny_roots,
        session_id: session_id.to_string(),
        project_id: None,
        approved_scopes: Vec::new(),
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
}

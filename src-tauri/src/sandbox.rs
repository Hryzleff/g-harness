//! Canonical path allowlists handed to the pi permission extension.
//!
//! The extension is the enforcement point for every `read`, `grep`, `find`,
//! `ls`, `write` and `edit` call. This module decides which roots may ever be
//! in those lists. Runtime internals (`agent`, `sessions`, the SQLite database)
//! and their parent directories are never allowed, even when a project folder
//! would otherwise contain them.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::error::AppError;

pub const WRITE_ROOTS_ENV: &str = "PI_HARNESS_WRITE_ROOTS";
pub const READ_ROOTS_ENV: &str = "PI_HARNESS_READ_ROOTS";
pub const ALLOWED_FILES_ENV: &str = "PI_HARNESS_ALLOWED_FILES";
pub const DENY_ROOTS_ENV: &str = "PI_HARNESS_DENY_ROOTS";

#[derive(Debug, Clone, Default)]
pub struct SandboxPaths {
    pub write_roots: Vec<PathBuf>,
    pub read_roots: Vec<PathBuf>,
    pub allowed_files: Vec<PathBuf>,
    pub deny_roots: Vec<PathBuf>,
}

impl SandboxPaths {
    /// Environment overlay for one pi process. Every value is a JSON array of
    /// absolute strings; the extension parses them at startup.
    pub fn env_pairs(&self) -> Vec<(String, String)> {
        let encode = |paths: &[PathBuf]| {
            serde_json::to_string(
                &paths
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect::<Vec<_>>(),
            )
            .unwrap_or_else(|_| "[]".to_string())
        };
        vec![
            (WRITE_ROOTS_ENV.to_string(), encode(&self.write_roots)),
            (READ_ROOTS_ENV.to_string(), encode(&self.read_roots)),
            (ALLOWED_FILES_ENV.to_string(), encode(&self.allowed_files)),
            (DENY_ROOTS_ENV.to_string(), encode(&self.deny_roots)),
        ]
    }
}

fn canonical(path: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(path).ok()
}

fn is_ancestor_or_same(ancestor: &Path, path: &Path) -> bool {
    path.starts_with(ancestor)
}

/// The runtime paths no tool may read or write. The database is a file, the
/// other two are directories; `deny_roots` is used as a path prefix list.
pub fn forbidden_roots(config_dir: &Path, runtime_dir: &Path, session_id: &str) -> Vec<PathBuf> {
    let session_root = runtime_dir.join("pi").join(session_id);
    let config_root = canonical(config_dir).unwrap_or_else(|| config_dir.to_path_buf());
    let session_root = canonical(&session_root).unwrap_or(session_root);
    vec![
        session_root.join("agent"),
        session_root.join("sessions"),
        config_root.join("g-harness.db"),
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
    project_folders: &[String],
    active_skill_files: &[PathBuf],
    attachments: &[String],
) -> Result<SandboxPaths, AppError> {
    let session_root = runtime_dir.join("pi").join(session_id);
    let workspace = session_root.join("workspace");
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
        write_roots: write_roots.into_iter().collect(),
        read_roots: read_roots.into_iter().collect(),
        allowed_files: allowed_files.into_iter().collect(),
        deny_roots,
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
            &[project.display().to_string()],
            &[],
            &[],
        )
        .unwrap();
        let workspace = std::fs::canonicalize(runtime.join("pi/sess-1/workspace")).unwrap();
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
    fn env_pairs_are_json_arrays() {
        let paths = SandboxPaths {
            write_roots: vec![PathBuf::from("C:/work")],
            read_roots: vec![PathBuf::from("C:/work"), PathBuf::from("C:/skills/x")],
            allowed_files: vec![PathBuf::from("C:/tmp/a.csv")],
            deny_roots: vec![PathBuf::from("C:/cfg/runtime/pi/s/agent")],
        };
        let env: std::collections::HashMap<_, _> = paths.env_pairs().into_iter().collect();
        assert_eq!(env[WRITE_ROOTS_ENV], "[\"C:/work\"]");
        assert_eq!(env[READ_ROOTS_ENV], "[\"C:/work\",\"C:/skills/x\"]");
        assert_eq!(env[ALLOWED_FILES_ENV], "[\"C:/tmp/a.csv\"]");
        assert_eq!(env[DENY_ROOTS_ENV], "[\"C:/cfg/runtime/pi/s/agent\"]");
    }
}

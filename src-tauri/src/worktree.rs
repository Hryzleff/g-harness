use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use serde::{Deserialize, Serialize};

use crate::error::AppError;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeInfo {
    pub path: String,
    pub branch: String,
    pub base_branch: String,
    pub repo_root: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeStatus {
    pub path: String,
    pub branch: String,
    pub base_branch: String,
    pub dirty_files: Vec<String>,
    pub ahead_commits: u32,
    pub diff_stat: String,
}

fn strip_windows_verbatim(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

fn git_output(cwd: &Path, args: &[&str]) -> Result<String, AppError> {
    let mut cmd = Command::new("git");
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.arg("-C")
        .arg(cwd)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let output = cmd
        .output()
        .map_err(|err| AppError::Other(format!("Failed to execute git: {err}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let detail = if !stderr.is_empty() { stderr } else { stdout };
        return Err(AppError::Other(if detail.is_empty() {
            format!(
                "git {} failed with status {}",
                args.join(" "),
                output.status
            )
        } else {
            detail
        }));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn sanitize_branch_slug(hint: Option<&str>) -> String {
    let mut slug = String::new();
    let mut last_dash = false;
    for ch in hint.unwrap_or("").chars().flat_map(char::to_lowercase) {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch);
            last_dash = false;
        } else if !last_dash && !slug.is_empty() {
            slug.push('-');
            last_dash = true;
        }
        if slug.len() >= 32 {
            break;
        }
    }
    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() {
        "task".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Returns the active branch name of `repo_root`, or `"HEAD"` when detached.
pub fn current_branch(repo_root: &Path) -> Result<String, AppError> {
    git_output(repo_root, &["rev-parse", "--abbrev-ref", "HEAD"])
}

pub fn create_worktree(
    repo_folder: &Path,
    runtime_dir: &Path,
    session_id: &str,
    branch_hint: Option<&str>,
) -> Result<WorktreeInfo, AppError> {
    if !repo_folder.is_dir() {
        return Err(AppError::Other(
            "Project folder does not exist on disk".into(),
        ));
    }
    let toplevel = git_output(repo_folder, &["rev-parse", "--show-toplevel"])?;
    let repo_root = strip_windows_verbatim(
        &std::fs::canonicalize(&toplevel).unwrap_or_else(|_| PathBuf::from(&toplevel)),
    );
    let base_branch = git_output(&repo_root, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    if base_branch == "HEAD" {
        return Err(AppError::Other(
            "Repository is in detached HEAD state; checkout a branch before creating a worktree"
                .into(),
        ));
    }

    let slug = sanitize_branch_slug(branch_hint);
    let short: String = session_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .rev()
        .take(6)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    let short = if short.is_empty() {
        "wt".to_string()
    } else {
        short
    };
    let branch = format!("gh/{slug}-{short}");

    let worktrees_root = runtime_dir.join("worktrees");
    std::fs::create_dir_all(&worktrees_root)?;
    let target = strip_windows_verbatim(&worktrees_root.join(session_id));
    if target.exists() {
        return Err(AppError::Other(
            "Worktree path already exists for this session".into(),
        ));
    }

    let target_str = target.to_string_lossy().to_string();
    git_output(
        &repo_root,
        &["worktree", "add", "-b", &branch, &target_str, "HEAD"],
    )?;

    let canonical_target =
        strip_windows_verbatim(&std::fs::canonicalize(&target).unwrap_or(target));
    Ok(WorktreeInfo {
        path: canonical_target.to_string_lossy().to_string(),
        branch,
        base_branch,
        repo_root: repo_root.to_string_lossy().to_string(),
    })
}

pub fn worktree_status(
    worktree_path: &Path,
    base_branch: &str,
) -> Result<WorktreeStatus, AppError> {
    if !worktree_path.is_dir() {
        return Err(AppError::Other("Worktree directory does not exist".into()));
    }
    let branch = git_output(worktree_path, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    let porcelain = git_output(worktree_path, &["status", "--porcelain"])?;
    let dirty_files: Vec<String> = porcelain
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect();
    let range = format!("{base_branch}..HEAD");
    let ahead_commits = git_output(worktree_path, &["rev-list", "--count", &range])
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    let diff_stat = git_output(worktree_path, &["diff", "--stat"]).unwrap_or_default();

    Ok(WorktreeStatus {
        path: worktree_path.to_string_lossy().to_string(),
        branch,
        base_branch: base_branch.to_string(),
        dirty_files,
        ahead_commits,
        diff_stat,
    })
}

pub fn merge_worktree(
    repo_root: &Path,
    worktree_path: &Path,
    branch: &str,
    base_branch: &str,
    commit_message: Option<&str>,
) -> Result<String, AppError> {
    let active_branch = current_branch(repo_root)?;
    if active_branch == "HEAD" {
        return Err(AppError::Other(
            "Main repository is in detached HEAD state; checkout a branch before merging worktree."
                .into(),
        ));
    }
    let target_branch = if base_branch.trim().is_empty() || base_branch == "HEAD" {
        active_branch.as_str()
    } else if active_branch != base_branch {
        return Err(AppError::Other(format!(
            "Main repository is on branch '{active_branch}', expected '{base_branch}'; checkout '{base_branch}' before merging worktree."
        )));
    } else {
        base_branch
    };

    let main_dirty = git_output(repo_root, &["status", "--porcelain"])?;
    if !main_dirty.trim().is_empty() {
        return Err(AppError::Other(
            "Main repository has uncommitted changes; commit or stash them before merging worktree."
                .into(),
        ));
    }

    if worktree_path.is_dir() {
        let wt_dirty = git_output(worktree_path, &["status", "--porcelain"])?;
        if !wt_dirty.trim().is_empty() {
            git_output(worktree_path, &["add", "-A"])?;
            let msg = commit_message
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("Worktree changes on {branch}"));
            git_output(worktree_path, &["commit", "-m", &msg])?;
        }
    }

    let merge_msg = format!("Merge worktree {branch} into {target_branch}");
    if let Err(err) = git_output(repo_root, &["merge", "--no-ff", branch, "-m", &merge_msg]) {
        let _ = git_output(repo_root, &["merge", "--abort"]);
        return Err(err);
    }

    let wt_str = worktree_path.to_string_lossy().to_string();
    let _ = git_output(repo_root, &["worktree", "remove", "--force", &wt_str]);
    let _ = git_output(repo_root, &["branch", "-d", branch]);
    Ok(merge_msg)
}

pub fn discard_worktree(
    repo_root: &Path,
    worktree_path: &Path,
    branch: &str,
) -> Result<(), AppError> {
    let wt_str = worktree_path.to_string_lossy().to_string();
    let _ = git_output(repo_root, &["worktree", "remove", "--force", &wt_str]);
    let _ = git_output(repo_root, &["branch", "-D", branch]);
    if worktree_path.exists() {
        let _ = std::fs::remove_dir_all(worktree_path);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gh-wt-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        strip_windows_verbatim(&std::fs::canonicalize(&dir).unwrap_or(dir))
    }

    fn init_repo() -> PathBuf {
        let repo = temp_dir("repo");
        git_output(&repo, &["init", "-b", "main"]).unwrap();
        git_output(&repo, &["config", "user.email", "test@gharness.local"]).unwrap();
        git_output(&repo, &["config", "user.name", "G Harness"]).unwrap();
        std::fs::write(repo.join("README.md"), "base\n").unwrap();
        git_output(&repo, &["add", "README.md"]).unwrap();
        git_output(&repo, &["commit", "-m", "init"]).unwrap();
        repo
    }

    #[test]
    fn create_status_and_merge_worktree_roundtrip() {
        let repo = init_repo();
        let runtime = temp_dir("runtime");

        let info = create_worktree(&repo, &runtime, "ses-123456", Some("Fix Auth")).unwrap();
        assert!(info.branch.starts_with("gh/fix-auth-"), "{}", info.branch);
        assert_eq!(info.base_branch, "main");
        let wt_path = PathBuf::from(&info.path);
        assert!(wt_path.is_dir());

        // Edit in worktree; main repo remains untouched.
        std::fs::write(wt_path.join("feature.txt"), "isolated-work\n").unwrap();
        assert!(!repo.join("feature.txt").exists());

        let status = worktree_status(&wt_path, &info.base_branch).unwrap();
        assert_eq!(status.dirty_files.len(), 1);

        // Dirty main repo refuses merge safely.
        std::fs::write(repo.join("README.md"), "dirty\n").unwrap();
        assert!(merge_worktree(
            Path::new(&info.repo_root),
            &wt_path,
            &info.branch,
            &info.base_branch,
            None
        )
        .is_err());

        // Clean main repo merges cleanly and removes worktree.
        git_output(&repo, &["checkout", "--", "README.md"]).unwrap();
        merge_worktree(
            Path::new(&info.repo_root),
            &wt_path,
            &info.branch,
            &info.base_branch,
            Some("Add feature.txt"),
        )
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(repo.join("feature.txt"))
                .unwrap()
                .trim(),
            "isolated-work"
        );
        assert!(!wt_path.exists());

        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&runtime);
    }

    #[test]
    fn discard_worktree_removes_directory_and_branch() {
        let repo = init_repo();
        let runtime = temp_dir("runtime-discard");

        let info = create_worktree(&repo, &runtime, "ses-abcdef", None).unwrap();
        let wt_path = PathBuf::from(&info.path);
        std::fs::write(wt_path.join("temp.txt"), "discard me\n").unwrap();

        discard_worktree(Path::new(&info.repo_root), &wt_path, &info.branch).unwrap();
        assert!(!wt_path.exists());
        assert!(!repo.join("temp.txt").exists());

        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&runtime);
    }

    #[test]
    fn merge_worktree_rejects_detached_head_on_main_repo() {
        let repo = init_repo();
        let runtime = temp_dir("runtime-detached");

        let info = create_worktree(&repo, &runtime, "ses-detach", Some("Detached")).unwrap();
        let wt_path = PathBuf::from(&info.path);
        std::fs::write(wt_path.join("change.txt"), "work\n").unwrap();

        let head_sha = git_output(&repo, &["rev-parse", "HEAD"]).unwrap();
        git_output(&repo, &["checkout", "--detach", &head_sha]).unwrap();
        assert_eq!(current_branch(&repo).unwrap(), "HEAD");

        let err = merge_worktree(
            Path::new(&info.repo_root),
            &wt_path,
            &info.branch,
            &info.base_branch,
            None,
        )
        .expect_err("detached HEAD must refuse merge");
        assert!(err.to_string().contains("detached HEAD"), "{err}");
        assert!(
            wt_path.is_dir(),
            "worktree must remain intact after refusal"
        );

        discard_worktree(Path::new(&info.repo_root), &wt_path, &info.branch).unwrap();
        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&runtime);
    }
}

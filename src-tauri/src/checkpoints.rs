use std::collections::{BTreeSet, HashMap};
use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::skills::atomic_write;

const MAX_SNAPSHOT_FILE_BYTES: usize = 512 * 1024;
const MAX_SNAPSHOT_FILES: usize = 2000;
const MAX_DIFF_LINES_FOR_LCS: usize = 2000;
const MAX_LARGE_DIFF_DETAIL_LINES: usize = 200;
const LARGE_DIFF_PREVIEW_LINES: usize = 20;
const DIFF_CONTEXT_LINES: usize = 3;

const SKIP_DIR_NAMES: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    ".venv",
    "__pycache__",
    ".next",
    "build",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileChange {
    pub path: String,
    pub existed_before: bool,
    pub before_content: Option<String>,
    pub after_content: Option<String>,
    pub diff: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnCheckpoint {
    pub id: String,
    pub session_id: String,
    pub message_id: String,
    pub created_at: String,
    pub files: Vec<FileChange>,
}

#[derive(Clone, Copy)]
enum DiffOp<'a> {
    Equal(usize, usize, &'a str),
    Delete(usize, &'a str),
    Insert(usize, &'a str),
}

/// Computes a unified diff with up to 3 lines of context per hunk.
/// Returns an empty string if `old` and `new` have identical lines.
/// Guards against inputs exceeding 2000 lines to avoid quadratic DP memory/time.
pub fn unified_diff(old: &str, new: &str, label: &str) -> String {
    let old_lines: Vec<&str> = old.lines().collect();
    let new_lines: Vec<&str> = new.lines().collect();

    let mut prefix = 0;
    let min_len = old_lines.len().min(new_lines.len());
    while prefix < min_len && old_lines[prefix] == new_lines[prefix] {
        prefix += 1;
    }

    let mut suffix = 0;
    let max_suffix = (old_lines.len() - prefix).min(new_lines.len() - prefix);
    while suffix < max_suffix
        && old_lines[old_lines.len() - 1 - suffix] == new_lines[new_lines.len() - 1 - suffix]
    {
        suffix += 1;
    }

    if prefix + suffix == old_lines.len() && prefix + suffix == new_lines.len() {
        return String::new();
    }

    if old_lines.len() > MAX_DIFF_LINES_FOR_LCS || new_lines.len() > MAX_DIFF_LINES_FOR_LCS {
        return large_file_diff(&old_lines, &new_lines, prefix, suffix, label);
    }

    let mid_old = &old_lines[prefix..old_lines.len() - suffix];
    let mid_new = &new_lines[prefix..new_lines.len() - suffix];
    let m = mid_old.len();
    let n = mid_new.len();
    let cols = n + 1;

    let mut dp = vec![0u32; (m + 1) * cols];
    for i in (0..m).rev() {
        for j in (0..n).rev() {
            dp[i * cols + j] = if mid_old[i] == mid_new[j] {
                dp[(i + 1) * cols + (j + 1)] + 1
            } else {
                dp[(i + 1) * cols + j].max(dp[i * cols + (j + 1)])
            };
        }
    }

    let mut ops = Vec::with_capacity(old_lines.len() + n);
    for (idx, line) in old_lines[..prefix].iter().enumerate() {
        ops.push(DiffOp::Equal(idx, idx, line));
    }

    let (mut i, mut j) = (0, 0);
    while i < m && j < n {
        if mid_old[i] == mid_new[j] {
            ops.push(DiffOp::Equal(prefix + i, prefix + j, mid_old[i]));
            i += 1;
            j += 1;
        } else if dp[(i + 1) * cols + j] >= dp[i * cols + (j + 1)] {
            ops.push(DiffOp::Delete(prefix + i, mid_old[i]));
            i += 1;
        } else {
            ops.push(DiffOp::Insert(prefix + j, mid_new[j]));
            j += 1;
        }
    }
    while i < m {
        ops.push(DiffOp::Delete(prefix + i, mid_old[i]));
        i += 1;
    }
    while j < n {
        ops.push(DiffOp::Insert(prefix + j, mid_new[j]));
        j += 1;
    }

    let old_tail_base = old_lines.len() - suffix;
    let new_tail_base = new_lines.len() - suffix;
    for k in 0..suffix {
        ops.push(DiffOp::Equal(
            old_tail_base + k,
            new_tail_base + k,
            old_lines[old_tail_base + k],
        ));
    }

    format_hunks(&ops, label)
}

fn large_file_diff(
    old_lines: &[&str],
    new_lines: &[&str],
    prefix: usize,
    suffix: usize,
    label: &str,
) -> String {
    let mid_old_end = old_lines.len() - suffix;
    let mid_new_end = new_lines.len() - suffix;
    let mid_old = &old_lines[prefix..mid_old_end];
    let mid_new = &new_lines[prefix..mid_new_end];

    let lead_start = prefix.saturating_sub(DIFF_CONTEXT_LINES);
    let lead_count = prefix - lead_start;
    let trail_count = suffix.min(DIFF_CONTEXT_LINES);

    let old_count = lead_count + mid_old.len() + trail_count;
    let new_count = lead_count + mid_new.len() + trail_count;

    let old_start = if old_count > 0 {
        lead_start + 1
    } else {
        prefix
    };
    let new_start = if new_count > 0 {
        lead_start + 1
    } else {
        prefix
    };

    let mut out = String::new();
    let _ = writeln!(out, "--- a/{label}");
    let _ = writeln!(out, "+++ b/{label}");
    let _ = writeln!(
        out,
        "@@ -{old_start},{old_count} +{new_start},{new_count} @@"
    );

    for line in &old_lines[lead_start..prefix] {
        let _ = writeln!(out, " {line}");
    }

    if mid_old.len() + mid_new.len() <= MAX_LARGE_DIFF_DETAIL_LINES {
        for line in mid_old {
            let _ = writeln!(out, "-{line}");
        }
        for line in mid_new {
            let _ = writeln!(out, "+{line}");
        }
    } else {
        for line in mid_old.iter().take(LARGE_DIFF_PREVIEW_LINES) {
            let _ = writeln!(out, "-{line}");
        }
        if mid_old.len() > LARGE_DIFF_PREVIEW_LINES {
            let remaining = mid_old.len() - LARGE_DIFF_PREVIEW_LINES;
            let _ = writeln!(out, "-... ({remaining} more removed lines)");
        }
        for line in mid_new.iter().take(LARGE_DIFF_PREVIEW_LINES) {
            let _ = writeln!(out, "+{line}");
        }
        if mid_new.len() > LARGE_DIFF_PREVIEW_LINES {
            let remaining = mid_new.len() - LARGE_DIFF_PREVIEW_LINES;
            let _ = writeln!(out, "+... ({remaining} more added lines)");
        }
    }

    for line in &old_lines[mid_old_end..mid_old_end + trail_count] {
        let _ = writeln!(out, " {line}");
    }

    out
}

fn format_hunks(ops: &[DiffOp<'_>], label: &str) -> String {
    let change_indices: Vec<usize> = ops
        .iter()
        .enumerate()
        .filter_map(|(idx, op)| (!matches!(op, DiffOp::Equal(..))).then_some(idx))
        .collect();

    if change_indices.is_empty() {
        return String::new();
    }

    let mut hunks: Vec<(usize, usize)> = Vec::new();
    let mut hunk_start = change_indices[0].saturating_sub(DIFF_CONTEXT_LINES);
    let mut last_change = change_indices[0];

    for &idx in &change_indices[1..] {
        if idx <= last_change + 2 * DIFF_CONTEXT_LINES + 1 {
            last_change = idx;
        } else {
            let hunk_end = (last_change + DIFF_CONTEXT_LINES + 1).min(ops.len());
            hunks.push((hunk_start, hunk_end));
            hunk_start = idx.saturating_sub(DIFF_CONTEXT_LINES);
            last_change = idx;
        }
    }
    let hunk_end = (last_change + DIFF_CONTEXT_LINES + 1).min(ops.len());
    hunks.push((hunk_start, hunk_end));

    let mut out = String::new();
    let _ = writeln!(out, "--- a/{label}");
    let _ = writeln!(out, "+++ b/{label}");

    for (start, end) in hunks {
        let slice = &ops[start..end];
        let old_count = slice
            .iter()
            .filter(|op| matches!(op, DiffOp::Equal(..) | DiffOp::Delete(..)))
            .count();
        let new_count = slice
            .iter()
            .filter(|op| matches!(op, DiffOp::Equal(..) | DiffOp::Insert(..)))
            .count();

        let old_start = if old_count > 0 {
            slice
                .iter()
                .find_map(|op| match op {
                    DiffOp::Equal(old_idx, _, _) | DiffOp::Delete(old_idx, _) => Some(old_idx + 1),
                    DiffOp::Insert(..) => None,
                })
                .unwrap_or(0)
        } else {
            0
        };
        let new_start = if new_count > 0 {
            slice
                .iter()
                .find_map(|op| match op {
                    DiffOp::Equal(_, new_idx, _) | DiffOp::Insert(new_idx, _) => Some(new_idx + 1),
                    DiffOp::Delete(..) => None,
                })
                .unwrap_or(0)
        } else {
            0
        };

        let _ = writeln!(
            out,
            "@@ -{old_start},{old_count} +{new_start},{new_count} @@"
        );
        for op in slice {
            match op {
                DiffOp::Equal(_, _, line) => {
                    let _ = writeln!(out, " {line}");
                }
                DiffOp::Delete(_, line) => {
                    let _ = writeln!(out, "-{line}");
                }
                DiffOp::Insert(_, line) => {
                    let _ = writeln!(out, "+{line}");
                }
            }
        }
    }

    out
}

/// Captures UTF-8 text snapshots under `roots`, excluding `deny_roots`, symlinks,
/// build/dependency directories, binary files, files > 512 KiB, and > 2000 files total.
pub fn capture_pre_turn_snapshots(
    roots: &[PathBuf],
    deny_roots: &[PathBuf],
) -> HashMap<PathBuf, String> {
    let canon_roots: Vec<PathBuf> = roots
        .iter()
        .filter_map(|p| std::fs::canonicalize(p).ok())
        .collect();
    let canon_denies: Vec<PathBuf> = deny_roots
        .iter()
        .filter_map(|p| resolve_path_for_containment(p).ok())
        .collect();

    let mut snapshots = HashMap::new();
    for root in canon_roots {
        if snapshots.len() >= MAX_SNAPSHOT_FILES {
            break;
        }
        if is_denied(&root, &canon_denies) {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&root) else {
            continue;
        };
        if meta.is_dir() {
            walk_dir(&root, &canon_denies, &mut snapshots);
        } else if meta.is_file() {
            read_snapshot_file(&root, &meta, &mut snapshots);
        }
    }
    snapshots
}

fn walk_dir(dir: &Path, deny_roots: &[PathBuf], snapshots: &mut HashMap<PathBuf, String>) {
    if snapshots.len() >= MAX_SNAPSHOT_FILES {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };

    let mut sorted: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .collect();
    sorted.sort();

    for path in sorted {
        if snapshots.len() >= MAX_SNAPSHOT_FILES {
            break;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name == ".git" {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() && SKIP_DIR_NAMES.contains(&name) {
            continue;
        }
        let Ok(canon) = std::fs::canonicalize(&path) else {
            continue;
        };
        if is_denied(&canon, deny_roots) {
            continue;
        }
        if meta.is_dir() {
            walk_dir(&canon, deny_roots, snapshots);
        } else if meta.is_file() {
            read_snapshot_file(&canon, &meta, snapshots);
        }
    }
}

fn read_snapshot_file(
    canon_path: &Path,
    meta: &std::fs::Metadata,
    snapshots: &mut HashMap<PathBuf, String>,
) {
    if snapshots.len() >= MAX_SNAPSHOT_FILES || snapshots.contains_key(canon_path) {
        return;
    }
    if meta.len() as usize > MAX_SNAPSHOT_FILE_BYTES {
        return;
    }
    let Ok(bytes) = std::fs::read(canon_path) else {
        return;
    };
    if bytes.len() > MAX_SNAPSHOT_FILE_BYTES {
        return;
    }
    let Ok(text) = String::from_utf8(bytes) else {
        return;
    };
    snapshots.insert(canon_path.to_path_buf(), text);
}

/// Computes sorted per-file changes and unified diffs by comparing `before` against
/// a fresh post-turn snapshot of `roots`.
pub fn compute_turn_changes(
    before: &HashMap<PathBuf, String>,
    roots: &[PathBuf],
    deny_roots: &[PathBuf],
) -> Vec<FileChange> {
    let after = capture_pre_turn_snapshots(roots, deny_roots);
    let canon_roots: Vec<PathBuf> = roots
        .iter()
        .filter_map(|p| std::fs::canonicalize(p).ok())
        .collect();

    let mut all_paths: BTreeSet<&PathBuf> = BTreeSet::new();
    all_paths.extend(before.keys());
    all_paths.extend(after.keys());

    let mut changes = Vec::new();
    for path in all_paths {
        let label = display_label(path, &canon_roots);
        let path_str = crate::os_sandbox::strip_verbatim_prefix(path)
            .to_string_lossy()
            .into_owned();

        match (before.get(path), after.get(path)) {
            (None, Some(after_text)) => {
                changes.push(FileChange {
                    path: path_str,
                    existed_before: false,
                    before_content: None,
                    after_content: Some(after_text.clone()),
                    diff: unified_diff("", after_text, &label),
                });
            }
            (Some(before_text), None) => {
                changes.push(FileChange {
                    path: path_str,
                    existed_before: true,
                    before_content: Some(before_text.clone()),
                    after_content: None,
                    diff: unified_diff(before_text, "", &label),
                });
            }
            (Some(before_text), Some(after_text)) if before_text != after_text => {
                changes.push(FileChange {
                    path: path_str,
                    existed_before: true,
                    before_content: Some(before_text.clone()),
                    after_content: Some(after_text.clone()),
                    diff: unified_diff(before_text, after_text, &label),
                });
            }
            _ => {}
        }
    }

    changes
}

fn display_label(path: &Path, canon_roots: &[PathBuf]) -> String {
    let best_rel = canon_roots
        .iter()
        .filter_map(|root| {
            path.strip_prefix(root)
                .ok()
                .map(|rel| (root.components().count(), rel))
        })
        .max_by_key(|(depth, _)| *depth)
        .map(|(_, rel)| rel);

    if let Some(rel) = best_rel {
        let s = rel.to_string_lossy().replace('\\', "/");
        if !s.is_empty() {
            return s;
        }
    }

    let clean = crate::os_sandbox::strip_verbatim_prefix(path);
    clean.to_string_lossy().replace('\\', "/")
}

/// Restores or removes files recorded in `changes`, failing closed if any target
/// resolves outside `allowed_roots` or inside `deny_roots`.
pub fn rollback_changes(
    changes: &[FileChange],
    allowed_roots: &[PathBuf],
    deny_roots: &[PathBuf],
) -> Result<usize, AppError> {
    let canon_allowed: Vec<PathBuf> = allowed_roots
        .iter()
        .filter_map(|p| std::fs::canonicalize(p).ok())
        .collect();
    let canon_denied: Vec<PathBuf> = deny_roots
        .iter()
        .filter_map(|p| resolve_path_for_containment(p).ok())
        .collect();

    let mut targets: Vec<(PathBuf, &FileChange)> = Vec::with_capacity(changes.len());
    for change in changes {
        let raw_target = Path::new(&change.path);
        let resolved = resolve_path_for_containment(raw_target)?;

        if !canon_allowed.iter().any(|root| resolved.starts_with(root)) {
            return Err(AppError::Denied(format!(
                "Rollback path is outside allowed roots: {}",
                raw_target.display()
            )));
        }
        if is_denied(&resolved, &canon_denied) {
            return Err(AppError::Denied(format!(
                "Rollback path is inside a denied root: {}",
                raw_target.display()
            )));
        }
        // Pre-flight conflict check: fail closed before mutating any file if a
        // target was modified or recreated after the checkpoint was captured.
        match &change.after_content {
            Some(expected_after) => {
                let on_disk = std::fs::read_to_string(&resolved).map_err(|_| {
                    AppError::Denied(format!(
                        "Rollback conflict: {} was removed or became unreadable after checkpoint",
                        raw_target.display()
                    ))
                })?;
                if &on_disk != expected_after {
                    return Err(AppError::Denied(format!(
                        "Rollback conflict: {} was modified after this checkpoint",
                        raw_target.display()
                    )));
                }
            }
            None => {
                if resolved.exists() {
                    return Err(AppError::Denied(format!(
                        "Rollback conflict: {} was recreated after this checkpoint",
                        raw_target.display()
                    )));
                }
            }
        }
        targets.push((resolved, change));
    }

    let mut count = 0;
    for (resolved, change) in targets {
        if change.existed_before {
            let content = change.before_content.as_deref().unwrap_or("");
            atomic_write(&resolved, content)?;
            count += 1;
        } else if resolved.exists() {
            std::fs::remove_file(&resolved)?;
            count += 1;
        }
    }

    Ok(count)
}

fn is_denied(canon_path: &Path, deny_roots: &[PathBuf]) -> bool {
    deny_roots.iter().any(|deny| canon_path.starts_with(deny))
}

/// Resolves `target` without allowing `..` traversal or symlinks.
/// If `target` does not exist yet, canonicalizes the nearest existing ancestor
/// and appends the remaining normal path components.
fn resolve_path_for_containment(target: &Path) -> Result<PathBuf, AppError> {
    if target.as_os_str().is_empty() {
        return Err(AppError::Denied("Empty path is not allowed".into()));
    }
    for component in target.components() {
        if matches!(component, Component::ParentDir) {
            return Err(AppError::Denied(format!(
                "Path traversal ('..') is not allowed: {}",
                target.display()
            )));
        }
    }

    match std::fs::symlink_metadata(target) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(AppError::Denied(format!(
                    "Symlink target is not allowed: {}",
                    target.display()
                )));
            }
            std::fs::canonicalize(target).map_err(|e| {
                AppError::Denied(format!("Cannot canonicalize {}: {e}", target.display()))
            })
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            let mut probe = target.to_path_buf();
            let mut tail: Vec<OsString> = Vec::new();

            loop {
                let Some(name) = probe.file_name().map(|n| n.to_os_string()) else {
                    return Err(AppError::Denied(format!(
                        "No existing ancestor for path: {}",
                        target.display()
                    )));
                };
                tail.push(name);
                if !probe.pop() || probe.as_os_str().is_empty() {
                    return Err(AppError::Denied(format!(
                        "No existing ancestor for path: {}",
                        target.display()
                    )));
                }

                match std::fs::symlink_metadata(&probe) {
                    Ok(meta) => {
                        if meta.file_type().is_symlink() {
                            return Err(AppError::Denied(format!(
                                "Symlink ancestor is not allowed: {}",
                                probe.display()
                            )));
                        }
                        let mut resolved = std::fs::canonicalize(&probe).map_err(|e| {
                            AppError::Denied(format!(
                                "Cannot canonicalize ancestor {}: {e}",
                                probe.display()
                            ))
                        })?;
                        for segment in tail.into_iter().rev() {
                            resolved.push(segment);
                        }
                        return Ok(resolved);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(e) => {
                        return Err(AppError::Denied(format!(
                            "Cannot inspect ancestor {}: {e}",
                            probe.display()
                        )));
                    }
                }
            }
        }
        Err(err) => Err(AppError::Denied(format!(
            "Cannot inspect path {}: {err}",
            target.display()
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(prefix: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("{prefix}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn unified_diff_formats_additions_deletions_and_context_hunks() {
        let old = (1..=12)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let new = [
            "line 1",
            "line 2",
            "line 3",
            "line 4 edited",
            "line 5",
            "line 6",
            "line 7",
            "line 8",
            "line 9",
            "line 10",
            "line 11",
            "line 11.5 inserted",
            "line 12",
        ]
        .join("\n");

        let diff = unified_diff(&old, &new, "src/example.rs");
        assert!(diff.starts_with("--- a/src/example.rs\n+++ b/src/example.rs\n"));
        assert!(diff.contains("@@ -1,7 +1,7 @@\n"));
        assert!(diff.contains("-line 4\n+line 4 edited\n"));
        assert!(diff.contains("@@ -9,4 +9,5 @@\n"));
        assert!(diff.contains("+line 11.5 inserted\n"));
        assert!(unified_diff(&old, &old, "src/example.rs").is_empty());
    }

    #[test]
    fn unified_diff_handles_large_inputs_without_quadratic_panic() {
        let mut old_lines: Vec<String> = (1..=2500).map(|i| format!("row {i}")).collect();
        let mut new_lines = old_lines.clone();
        new_lines[1200] = "row 1201 updated".to_string();
        let diff = unified_diff(&old_lines.join("\n"), &new_lines.join("\n"), "large.txt");
        assert!(diff.contains("--- a/large.txt"));
        assert!(diff.contains("-row 1201\n+row 1201 updated\n"));

        // Huge diff across >2000 lines also emits compact summary hunk safely.
        old_lines.iter_mut().for_each(|l| l.push_str(" old"));
        new_lines.iter_mut().for_each(|l| l.push_str(" new"));
        let huge_diff = unified_diff(&old_lines.join("\n"), &new_lines.join("\n"), "huge.txt");
        assert!(huge_diff.contains("more removed lines"));
        assert!(huge_diff.contains("more added lines"));
    }

    #[test]
    fn capture_pre_turn_snapshots_skips_ignored_dirs_binary_and_deny_roots() {
        let root = temp_dir("gh-ckpt-snap");
        let deny = root.join("secret");
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(&deny).unwrap();

        std::fs::write(root.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::write(
            root.join("node_modules/pkg/index.js"),
            "module.exports = 1;\n",
        )
        .unwrap();
        std::fs::write(deny.join("token.txt"), "secret-value").unwrap();
        std::fs::write(root.join("src/binary.bin"), [0xff, 0xfe, 0x00, 0x80]).unwrap();
        std::fs::write(
            root.join("src/oversize.txt"),
            "a".repeat(MAX_SNAPSHOT_FILE_BYTES + 1),
        )
        .unwrap();
        std::fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();

        let snap =
            capture_pre_turn_snapshots(std::slice::from_ref(&root), std::slice::from_ref(&deny));
        assert_eq!(snap.len(), 1);
        let expected_key = std::fs::canonicalize(root.join("src/main.rs")).unwrap();
        assert_eq!(
            snap.get(&expected_key).map(String::as_str),
            Some("fn main() {}\n")
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn compute_turn_changes_and_rollback_round_trips_created_modified_deleted() {
        let root = temp_dir("gh-ckpt-roundtrip");
        let keep_mod = root.join("mod.txt");
        let to_del = root.join("sub/del.txt");
        std::fs::create_dir_all(to_del.parent().unwrap()).unwrap();
        std::fs::write(&keep_mod, "before line\n").unwrap();
        std::fs::write(&to_del, "will be deleted\n").unwrap();

        let before = capture_pre_turn_snapshots(std::slice::from_ref(&root), &[]);

        // Mutate workspace during turn: modify, delete, create.
        let created = root.join("new.txt");
        std::fs::write(&keep_mod, "after line\n").unwrap();
        std::fs::remove_file(&to_del).unwrap();
        std::fs::write(&created, "brand new\n").unwrap();

        let changes = compute_turn_changes(&before, std::slice::from_ref(&root), &[]);
        assert_eq!(changes.len(), 3);

        let mod_change = changes
            .iter()
            .find(|c| c.path.ends_with("mod.txt"))
            .unwrap();
        assert!(mod_change.existed_before);
        assert!(
            !mod_change.path.starts_with(r"\\?\"),
            "verbatim prefix leaked into FileChange.path: {}",
            mod_change.path
        );
        assert!(mod_change.diff.contains("--- a/mod.txt"));
        assert!(mod_change.diff.contains("-before line\n+after line\n"));

        let new_change = changes
            .iter()
            .find(|c| c.path.ends_with("new.txt"))
            .unwrap();
        assert!(!new_change.existed_before);
        assert!(new_change.diff.contains("+++ b/new.txt"));
        assert!(new_change.diff.contains("+brand new\n"));

        let del_change = changes
            .iter()
            .find(|c| c.path.ends_with("del.txt"))
            .unwrap();
        assert!(del_change.existed_before);
        assert!(del_change.diff.contains("--- a/sub/del.txt"));
        assert!(del_change.diff.contains("-will be deleted\n"));

        let restored = rollback_changes(&changes, std::slice::from_ref(&root), &[]).unwrap();
        assert_eq!(restored, 3);
        assert_eq!(std::fs::read_to_string(&keep_mod).unwrap(), "before line\n");
        assert_eq!(
            std::fs::read_to_string(&to_del).unwrap(),
            "will be deleted\n"
        );
        assert!(!created.exists());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn rollback_changes_denies_outside_allowed_or_inside_deny_roots() {
        let allowed = temp_dir("gh-ckpt-allowed");
        let outside = temp_dir("gh-ckpt-outside");
        let denied = allowed.join("agent");
        std::fs::create_dir_all(&denied).unwrap();

        let outside_file = outside.join("escape.txt");
        let denied_file = denied.join("sandbox.json");
        let traversal_file = allowed.join("..").join("escape.txt");

        for bad_target in [outside_file, denied_file, traversal_file] {
            let change = FileChange {
                path: bad_target.to_string_lossy().into_owned(),
                existed_before: true,
                before_content: Some("pwned".into()),
                after_content: None,
                diff: String::new(),
            };
            let err = rollback_changes(
                &[change],
                std::slice::from_ref(&allowed),
                std::slice::from_ref(&denied),
            )
            .unwrap_err();
            assert!(
                matches!(err, AppError::Denied(_)),
                "expected AppError::Denied, got {err:?}"
            );
        }

        let _ = std::fs::remove_dir_all(&allowed);
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[test]
    fn rollback_changes_fails_closed_on_post_checkpoint_conflict_atomically() {
        let root = temp_dir("gh-ckpt-conflict");
        let clean = root.join("clean.txt");
        let dirty = root.join("dirty.txt");
        std::fs::write(&clean, "before clean\n").unwrap();
        std::fs::write(&dirty, "before dirty\n").unwrap();

        let before = capture_pre_turn_snapshots(std::slice::from_ref(&root), &[]);
        std::fs::write(&clean, "after clean\n").unwrap();
        std::fs::write(&dirty, "after dirty\n").unwrap();
        let changes = compute_turn_changes(&before, std::slice::from_ref(&root), &[]);

        // User edits `dirty.txt` manually after the checkpoint.
        std::fs::write(&dirty, "manual user edit\n").unwrap();

        let err = rollback_changes(&changes, std::slice::from_ref(&root), &[]).unwrap_err();
        assert!(
            matches!(err, AppError::Denied(ref msg) if msg.contains("Rollback conflict")),
            "expected rollback conflict denial, got {err:?}"
        );
        // Atomic pre-flight: neither `clean.txt` nor `dirty.txt` was touched.
        assert_eq!(std::fs::read_to_string(&clean).unwrap(), "after clean\n");
        assert_eq!(
            std::fs::read_to_string(&dirty).unwrap(),
            "manual user edit\n"
        );

        let _ = std::fs::remove_dir_all(&root);
    }
}

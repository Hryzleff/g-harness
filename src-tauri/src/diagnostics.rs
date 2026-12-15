use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const MAX_DIAG_LINES: usize = 15;
const MAX_DIAG_CHARS: usize = 1_500;
const PY_TIMEOUT: Duration = Duration::from_secs(2);
const TS_TIMEOUT: Duration = Duration::from_secs(4);
const RS_TIMEOUT: Duration = Duration::from_secs(5);

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn apply_hidden_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

fn is_within_any(path: &Path, roots: &[PathBuf]) -> bool {
    roots.iter().any(|root| {
        let canonical_root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        path.starts_with(&canonical_root) || path.starts_with(root)
    })
}

fn find_project_marker(file: &Path, marker: &str, write_roots: &[PathBuf]) -> Option<PathBuf> {
    let mut cur = file.parent();
    while let Some(dir) = cur {
        if !is_within_any(dir, write_roots) {
            break;
        }
        if dir.join(marker).is_file() {
            return Some(dir.to_path_buf());
        }
        cur = dir.parent();
    }
    None
}

fn run_command_with_timeout(mut cmd: Command, timeout: Duration) -> Option<(bool, String)> {
    apply_hidden_window(&mut cmd);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().ok()?;
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_status)) => {
                let output = child.wait_with_output().ok()?;
                let mut combined = String::from_utf8_lossy(&output.stdout).to_string();
                let stderr = String::from_utf8_lossy(&output.stderr);
                if !stderr.trim().is_empty() {
                    if !combined.is_empty() && !combined.ends_with('\n') {
                        combined.push('\n');
                    }
                    combined.push_str(&stderr);
                }
                return Some((output.status.success(), combined));
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(30));
            }
            Err(_) => {
                let _ = child.kill();
                return None;
            }
        }
    }
}

fn bound_output(lines: Vec<String>) -> Option<String> {
    if lines.is_empty() {
        return None;
    }
    let joined = lines
        .into_iter()
        .take(MAX_DIAG_LINES)
        .collect::<Vec<_>>()
        .join("\n");
    let trimmed = joined.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.chars().count() > MAX_DIAG_CHARS {
        let mut head: String = trimmed.chars().take(MAX_DIAG_CHARS - 3).collect();
        head.push_str("...");
        Some(head)
    } else {
        Some(trimmed.to_string())
    }
}

fn check_json(file: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(file).ok()?;
    match serde_json::from_str::<serde_json::Value>(&raw) {
        Ok(_) => None,
        Err(err) => bound_output(vec![format!("JSON syntax error: {err}")]),
    }
}

fn check_python(file: &Path) -> Option<String> {
    let candidates = if cfg!(windows) {
        ["python", "python3"]
    } else {
        ["python3", "python"]
    };
    for bin in candidates {
        let mut cmd = Command::new(bin);
        cmd.arg("-c")
            .arg("import ast,sys; ast.parse(open(sys.argv[1], encoding='utf-8').read(), sys.argv[1])")
            .arg(file);
        if let Some((ok, output)) = run_command_with_timeout(cmd, PY_TIMEOUT) {
            if ok {
                return None;
            }
            let lines: Vec<String> = output
                .lines()
                .map(str::trim_end)
                .filter(|line| !line.is_empty())
                .map(str::to_string)
                .collect();
            return bound_output(lines);
        }
    }
    None
}

fn matches_target(line: &str, rel_slash: &str, file_name: &str) -> bool {
    let normalized = line.replace('\\', "/");
    if !rel_slash.is_empty() && normalized.contains(rel_slash) {
        return true;
    }
    !file_name.is_empty() && normalized.contains(file_name)
}

fn check_typescript(file: &Path, write_roots: &[PathBuf]) -> Option<String> {
    let project_root = find_project_marker(file, "tsconfig.json", write_roots)?;
    let tsc_bin = if cfg!(windows) {
        project_root.join("node_modules/.bin/tsc.cmd")
    } else {
        project_root.join("node_modules/.bin/tsc")
    };
    if !tsc_bin.is_file() {
        return None;
    }
    let mut cmd = Command::new(&tsc_bin);
    cmd.current_dir(&project_root)
        .arg("--noEmit")
        .arg("--pretty")
        .arg("false");
    let (ok, output) = run_command_with_timeout(cmd, TS_TIMEOUT)?;
    if ok {
        return None;
    }
    let rel = file
        .strip_prefix(&project_root)
        .unwrap_or(file)
        .to_string_lossy()
        .replace('\\', "/");
    let file_name = file
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let lines: Vec<String> = output
        .lines()
        .filter(|line| matches_target(line, &rel, file_name))
        .map(|line| line.trim().to_string())
        .collect();
    bound_output(lines)
}

fn check_rust(file: &Path, write_roots: &[PathBuf]) -> Option<String> {
    let crate_root = find_project_marker(file, "Cargo.toml", write_roots)?;
    let mut cmd = Command::new("cargo");
    cmd.current_dir(&crate_root)
        .arg("check")
        .arg("--message-format=short")
        .arg("--quiet");
    let (ok, output) = run_command_with_timeout(cmd, RS_TIMEOUT)?;
    if ok {
        return None;
    }
    let rel = file
        .strip_prefix(&crate_root)
        .unwrap_or(file)
        .to_string_lossy()
        .replace('\\', "/");
    let file_name = file
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let lines: Vec<String> = output
        .lines()
        .filter(|line| matches_target(line, &rel, file_name) && line.contains("error"))
        .map(|line| line.trim().to_string())
        .collect();
    bound_output(lines)
}

/// Runs fast, bounded post-edit syntax/type diagnostics on `path` when it lives
/// inside `write_roots` and outside `deny_roots`.
pub fn check_file(path: &Path, write_roots: &[PathBuf], deny_roots: &[PathBuf]) -> Option<String> {
    let canonical = std::fs::canonicalize(path).ok()?;
    if !canonical.is_file() {
        return None;
    }
    if is_within_any(&canonical, deny_roots) || !is_within_any(&canonical, write_roots) {
        return None;
    }

    let ext = canonical
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)?;
    match ext.as_str() {
        "json" => check_json(&canonical),
        "py" => check_python(&canonical),
        "ts" | "tsx" | "mts" | "cts" => check_typescript(&canonical, write_roots),
        "rs" => check_rust(&canonical, write_roots),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gh-diag-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::canonicalize(&dir).unwrap_or(dir)
    }

    #[test]
    fn json_diagnostics_detects_syntax_errors_and_enforces_roots() {
        let root = temp_dir("json");
        let denied = root.join("agent");
        let outside = temp_dir("outside");
        std::fs::create_dir_all(&denied).unwrap();

        let valid = root.join("ok.json");
        std::fs::write(&valid, r#"{"a": 1}"#).unwrap();
        assert_eq!(
            check_file(
                &valid,
                std::slice::from_ref(&root),
                std::slice::from_ref(&denied)
            ),
            None
        );

        let broken = root.join("broken.json");
        std::fs::write(&broken, "{broken").unwrap();
        let diag = check_file(
            &broken,
            std::slice::from_ref(&root),
            std::slice::from_ref(&denied),
        )
        .expect("broken json should report error");
        assert!(diag.contains("JSON syntax error"), "{diag}");

        let in_denied = denied.join("broken.json");
        std::fs::write(&in_denied, "{broken").unwrap();
        assert_eq!(
            check_file(
                &in_denied,
                std::slice::from_ref(&root),
                std::slice::from_ref(&denied)
            ),
            None,
            "denied roots must never be checked"
        );

        let in_outside = outside.join("broken.json");
        std::fs::write(&in_outside, "{broken").unwrap();
        assert_eq!(
            check_file(&in_outside, std::slice::from_ref(&root), &[denied]),
            None,
            "files outside write_roots must never be checked"
        );

        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&outside);
    }
}

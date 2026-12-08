//! Login-shell environment snapshot for spawning `pi` and stdio MCP servers.
//!
//! A GUI launched from the OS shortcut does not inherit the terminal's
//! environment, so `pi`, `node`, `npx` and `uvx` may be invisible even though
//! the user's shell finds them. On macOS/Linux the module asks `$SHELL` for its
//! environment, bounded by a hard timeout; on Windows there is no portable
//! login-shell probe, so the module only widens `PATH` with directories that
//! actually exist on the host.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;

#[cfg(any(unix, test))]
pub const PROBE_BEGIN: &str = "__GH_ENV_BEGIN__";
#[cfg(any(unix, test))]
pub const PROBE_END: &str = "__GH_ENV_END__";

/// A wedged rc file must not block the app forever; 4 s matches the plan.
#[cfg(unix)]
const PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(4);

#[cfg(windows)]
const PATH_SEPARATOR: char = ';';
#[cfg(not(windows))]
const PATH_SEPARATOR: char = ':';

/// Parses the marker-delimited `env` output; rc-file chatter outside the
/// markers is ignored. Returns `None` when either marker is missing, so a
/// half-written dump is never mistaken for a complete environment.
#[cfg(any(unix, test))]
pub fn parse_probe(stdout: &str) -> Option<Vec<(String, String)>> {
    let body_start = stdout.find(PROBE_BEGIN)? + PROBE_BEGIN.len();
    let rest = &stdout[body_start..];
    let body_end = rest.find(PROBE_END)?;

    let mut pairs = Vec::new();
    for line in rest[..body_end].lines() {
        let line = line.trim_end_matches('\r');
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if !is_env_name(key) {
            continue;
        }
        pairs.push((key.to_string(), value.to_string()));
    }
    Some(pairs)
}

/// `env` names are POSIX identifiers; anything else in the marker window is
/// chatter from an rc file, not an environment variable.
#[cfg(any(unix, test))]
fn is_env_name(key: &str) -> bool {
    let mut chars = key.chars();
    match chars.next() {
        Some(first) if first == '_' || first.is_ascii_alphabetic() => {}
        _ => return false,
    }
    chars.all(|c| c == '_' || c.is_ascii_alphanumeric())
}

/// Keys that must never be overlaid from the shell probe: they describe the
/// probe's own session, not the environment the child should run in.
pub fn is_denied(key: &str) -> bool {
    const DENIED: [&str; 13] = [
        "HOME",
        "PWD",
        "OLDPWD",
        "SHELL",
        "SHLVL",
        "_",
        "PS1",
        "PS2",
        "PS4",
        "PROMPT_COMMAND",
        "BASH_ENV",
        "ENV",
        "ZDOTDIR",
    ];
    let key = key.to_ascii_uppercase();
    DENIED.contains(&key.as_str())
}

/// Merges inherited PATH with the probe PATH (or static fallbacks),
/// de-duplicated, order kept. Entries are never trimmed, so directories with
/// spaces or unicode survive the join.
pub fn merge_path(inherited: &str, probed: Option<&str>) -> String {
    let mut seen = std::collections::HashSet::new();
    let mut merged: Vec<&str> = Vec::new();

    for source in std::iter::once(inherited).chain(probed) {
        for entry in source.split(PATH_SEPARATOR) {
            if entry.is_empty() {
                continue;
            }
            if seen.insert(dedupe_key(entry)) {
                merged.push(entry);
            }
        }
    }

    let separator = PATH_SEPARATOR.to_string();
    merged.join(&separator)
}

fn dedupe_key(entry: &str) -> String {
    if cfg!(windows) {
        // Windows paths are case-insensitive: `C:\Tools` is the same directory
        // as `c:\tools`.
        entry.to_ascii_lowercase()
    } else {
        entry.to_string()
    }
}

/// Windows sets `USERPROFILE`, POSIX shells set `HOME`.
fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

#[cfg(windows)]
fn fallback_candidates() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = home_dir() {
        dirs.push(home.join(".cargo").join("bin"));
        dirs.push(home.join(".bun").join("bin"));
        dirs.push(home.join(".volta").join("bin"));
        dirs.push(home.join(".local").join("bin"));
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        // npm's global prefix on Windows.
        dirs.push(PathBuf::from(appdata).join("npm"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        dirs.push(
            PathBuf::from(&local)
                .join("Microsoft")
                .join("WinGet")
                .join("Links"),
        );
        dirs.push(PathBuf::from(&local).join("pnpm"));
        dirs.push(PathBuf::from(&local).join("Programs").join("nodejs"));
    }
    if let Some(program_files) = std::env::var_os("ProgramFiles") {
        dirs.push(PathBuf::from(program_files).join("nodejs"));
    }
    dirs
}

#[cfg(unix)]
fn fallback_candidates() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = home_dir() {
        dirs.push(home.join(".local/bin"));
        dirs.push(home.join(".cargo/bin"));
        dirs.push(home.join(".npm-global/bin"));
        dirs.push(home.join(".bun/bin"));
        dirs.push(home.join(".volta/bin"));
    }
    dirs.push(PathBuf::from("/opt/homebrew/bin"));
    dirs.push(PathBuf::from("/usr/local/bin"));
    dirs
}

/// Extra dirs that exist on this host when the probe is unavailable.
pub fn fallback_bin_dirs() -> Vec<PathBuf> {
    let mut seen = std::collections::HashSet::new();
    fallback_candidates()
        .into_iter()
        .filter(|dir| dir.is_dir())
        .filter(|dir| seen.insert(dedupe_key(&dir.to_string_lossy())))
        .collect()
}

#[cfg(windows)]
fn probe() -> Option<Vec<(String, String)>> {
    // No login-shell probe on Windows: the process already inherits the user
    // PATH set at logon, and `fallback_bin_dirs` covers the common installers.
    None
}

#[cfg(unix)]
fn probe() -> Option<Vec<(String, String)>> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    let shell = std::env::var_os("SHELL").filter(|shell| !shell.is_empty())?;
    let script = format!("printf '%s\\n' {PROBE_BEGIN}; env; printf '%s\\n' {PROBE_END}");
    let mut child = Command::new(shell)
        .arg("-ilc")
        .arg(script)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;

    let mut stdout = child.stdout.take()?;
    // Drain the pipe on a thread so a large environment cannot deadlock the
    // child against a full pipe buffer while this thread waits for exit. The
    // result comes back over a channel: joining the reader could hang forever
    // if an rc file left a grandchild holding the inherited stdout pipe.
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        let _ = tx.send(buf);
    });

    let deadline = Instant::now() + PROBE_TIMEOUT;
    let mut timed_out = false;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                timed_out = true;
                break;
            }
        }
    }

    if timed_out {
        return None;
    }
    let remaining = deadline.saturating_duration_since(Instant::now());
    let output = rx.recv_timeout(remaining).ok()?;
    parse_probe(&String::from_utf8_lossy(&output))
}

fn build_env() -> HashMap<String, String> {
    let inherited_path = std::env::var("PATH").unwrap_or_default();
    let probed = probe();
    let probed_path = probed.as_ref().and_then(|pairs| {
        pairs
            .iter()
            .rev()
            .find(|(key, _)| key == "PATH")
            .map(|(_, value)| value.clone())
    });

    let fallback_path = if probed_path.is_none() {
        let separator = PATH_SEPARATOR.to_string();
        Some(
            fallback_bin_dirs()
                .iter()
                .map(|dir| dir.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join(&separator),
        )
    } else {
        None
    };

    let mut env = HashMap::new();
    if let Some(pairs) = &probed {
        for (key, value) in pairs {
            if key == "PATH" || is_denied(key) {
                continue;
            }
            env.insert(key.clone(), value.clone());
        }
    }

    let path = merge_path(
        &inherited_path,
        probed_path.as_deref().or(fallback_path.as_deref()),
    );
    env.insert("PATH".to_string(), path);
    env
}

/// Cached probe (never blocks twice). Always carries `PATH`; on Windows that is
/// the only key. Other keys are the probe's environment minus `is_denied`.
pub fn spawn_env() -> HashMap<String, String> {
    static ENV: OnceLock<HashMap<String, String>> = OnceLock::new();
    ENV.get_or_init(build_env).clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_ignores_rc_chatter_and_denies_identity_vars() {
        let out = "noise\n__GH_ENV_BEGIN__\nPATH=/a:/b\nHOME=/home/x\nPWD=/tmp\nLANG=C.UTF-8\n__GH_ENV_END__\ntrailing";
        let pairs = parse_probe(out).expect("parsed");
        assert!(pairs.iter().any(|(k, v)| k == "PATH" && v == "/a:/b"));
        assert!(is_denied("HOME") && is_denied("PWD") && is_denied("SHELL"));
        assert!(!is_denied("PATH") && !is_denied("LANG"));
    }

    #[test]
    fn merge_path_keeps_order_and_drops_duplicates() {
        let sep = if cfg!(windows) { ";" } else { ":" };
        let inherited = format!("/a{sep}/b");
        let probed = format!("/b{sep}/c");
        assert_eq!(
            merge_path(&inherited, Some(&probed)),
            format!("/a{sep}/b{sep}/c")
        );
    }

    #[test]
    fn merge_path_keeps_spaces_and_unicode() {
        let sep = if cfg!(windows) { ";" } else { ":" };
        let inherited = format!("/opt/My Tools{sep}/home/пользователь/bin");
        let probed = format!("/opt/My Tools{sep}/usr/local/bin");
        assert_eq!(
            merge_path(&inherited, Some(&probed)),
            format!("/opt/My Tools{sep}/home/пользователь/bin{sep}/usr/local/bin")
        );
    }

    #[test]
    fn fallback_candidates_never_add_pi_directories() {
        let pi_dirs: Vec<_> = fallback_candidates()
            .into_iter()
            .filter(|dir| {
                dir.components()
                    .any(|part| part.as_os_str() == std::ffi::OsStr::new(".pi"))
            })
            .collect();
        assert!(pi_dirs.is_empty(), "unexpected pi dirs: {pi_dirs:?}");
    }

    #[test]
    fn parse_probe_requires_both_markers() {
        assert!(parse_probe("PATH=/a:/b").is_none());
        assert!(parse_probe("__GH_ENV_BEGIN__\nPATH=/a:/b").is_none());
    }

    #[test]
    fn spawn_env_never_overlays_identity_vars() {
        let env = spawn_env();
        assert!(env.contains_key("PATH"));
        assert!(!env.contains_key("HOME"));
        assert!(!env.contains_key("SHELL"));
    }
}

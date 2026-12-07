//! Proxy settings for spawned children.
//!
//! The app's proxy must reach `pi` and the stdio MCP servers it starts, and the
//! model gateway on loopback must never be routed through that proxy: a proxied
//! `127.0.0.1` fails in ways that look like a dead model. Both spellings of each
//! variable are emitted, because tools disagree on which one they read.

use std::collections::{HashMap, HashSet};

use crate::shell_env;

/// Loopback names every `NO_PROXY` must contain.
pub const LOCAL_NO_PROXY: [&str; 3] = ["localhost", "127.0.0.1", "::1"];

/// Proxy names that are mirrored to their lowercase spelling.
const MIRRORED_PROXY_KEYS: [&str; 3] = ["HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY"];

fn is_proxy_key(key: &str) -> bool {
    let upper = key.to_ascii_uppercase();
    upper == "NO_PROXY" || MIRRORED_PROXY_KEYS.contains(&upper.as_str())
}

/// Merges the inherited `NO_PROXY` with the mandatory loopback entries:
/// comma-separated, de-duplicated (hostnames are case-insensitive), never with
/// a trailing or doubled comma.
pub fn merge_no_proxy(existing: Option<&str>) -> String {
    let mut entries: Vec<&str> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for entry in existing.unwrap_or_default().split(',') {
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }
        if seen.insert(entry.to_ascii_lowercase()) {
            entries.push(entry);
        }
    }

    for local in LOCAL_NO_PROXY {
        if seen.insert(local.to_string()) {
            entries.push(local);
        }
    }

    entries.join(",")
}

/// Finds a proxy value under either spelling, preferring the uppercase one.
/// An empty value counts as absent: it must never become an override that
/// blanks what the child would otherwise inherit.
fn lookup(inherited: &HashMap<String, String>, upper: &str) -> Option<String> {
    let lower = upper.to_ascii_lowercase();
    [inherited.get(upper), inherited.get(&lower)]
        .into_iter()
        .flatten()
        .map(|value| value.trim())
        .find(|value| !value.is_empty())
        .map(str::to_string)
}

/// Proxy overlay for a child process. Every key is emitted in both spellings;
/// `NO_PROXY`/`no_proxy` are always emitted and always carry the loopback
/// bypass.
pub fn proxy_vars(inherited: &HashMap<String, String>) -> Vec<(String, String)> {
    let mut vars: Vec<(String, String)> = Vec::new();

    for key in MIRRORED_PROXY_KEYS {
        if let Some(value) = lookup(inherited, key) {
            vars.push((key.to_string(), value.clone()));
            vars.push((key.to_ascii_lowercase(), value));
        }
    }

    let no_proxy = merge_no_proxy(lookup(inherited, "NO_PROXY").as_deref());
    vars.push(("NO_PROXY".to_string(), no_proxy.clone()));
    vars.push(("no_proxy".to_string(), no_proxy));

    vars
}

/// Full environment overlay for a child process: the login-shell environment
/// plus the proxy overlay.
///
/// Proxy values are taken from the shell environment when it carries them (a
/// GUI launched from a shortcut sees none of the terminal's variables) and from
/// the app's own environment otherwise. Anything else the child needs it
/// inherits from this process, so the result is an overlay, not a full dump.
pub fn child_env() -> Vec<(String, String)> {
    let shell = shell_env::spawn_env();

    let mut source: HashMap<String, String> = std::env::vars_os()
        .filter_map(|(key, value)| Some((key.into_string().ok()?, value.into_string().ok()?)))
        .collect();
    source.extend(
        shell
            .iter()
            .map(|(key, value)| (key.clone(), value.clone())),
    );

    let mut env: Vec<(String, String)> = shell
        .into_iter()
        .filter(|(key, _)| !is_proxy_key(key))
        .collect();
    env.extend(proxy_vars(&source));
    env
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_proxy_always_covers_loopback() {
        let merged = merge_no_proxy(Some("example.com"));
        assert!(merged.contains("example.com"));
        assert!(merged.contains("127.0.0.1"));
        assert!(merged.contains("localhost"));
        assert!(merged.contains("::1"));
    }

    #[test]
    fn proxy_vars_are_mirrored_in_lowercase() {
        let mut inherited = HashMap::new();
        inherited.insert("HTTPS_PROXY".to_string(), "http://p:3128".to_string());
        let vars = proxy_vars(&inherited);
        assert!(vars
            .iter()
            .any(|(k, v)| k == "https_proxy" && v == "http://p:3128"));
        assert!(vars.iter().any(|(k, _)| k == "NO_PROXY"));
    }

    #[test]
    fn merge_no_proxy_dedupes_without_a_trailing_comma() {
        let merged = merge_no_proxy(Some(" localhost , example.com ,, example.com "));
        assert_eq!(merged, "localhost,example.com,127.0.0.1,::1");
    }

    #[test]
    fn merge_no_proxy_only_loopback_has_no_leading_comma() {
        assert_eq!(merge_no_proxy(None), "localhost,127.0.0.1,::1");
        assert_eq!(merge_no_proxy(Some("  ")), "localhost,127.0.0.1,::1");
    }

    #[test]
    fn proxy_vars_keep_all_proxy_and_never_blank_an_inherited_proxy() {
        let mut inherited = HashMap::new();
        inherited.insert(
            "ALL_PROXY".to_string(),
            "socks5://127.0.0.1:1080".to_string(),
        );
        // An explicitly empty proxy must not become an empty override, and it
        // must not hide the value carried by the other spelling.
        inherited.insert("HTTPS_PROXY".to_string(), String::new());
        inherited.insert("http_proxy".to_string(), "http://lower:3128".to_string());
        inherited.insert("NO_PROXY".to_string(), "internal.example".to_string());

        let vars = proxy_vars(&inherited);
        let get = |name: &str| {
            vars.iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.as_str())
        };

        assert_eq!(get("ALL_PROXY"), Some("socks5://127.0.0.1:1080"));
        assert_eq!(get("HTTPS_PROXY"), None);
        assert_eq!(get("HTTP_PROXY"), Some("http://lower:3128"));
        assert_eq!(get("http_proxy"), Some("http://lower:3128"));
        let no_proxy = get("NO_PROXY").expect("NO_PROXY");
        assert!(no_proxy.starts_with("internal.example,"));
        assert_eq!(no_proxy, get("no_proxy").expect("no_proxy"));
    }

    #[test]
    fn child_env_combines_the_shell_env_with_one_proxy_overlay() {
        let env = child_env();
        let mut seen = std::collections::HashSet::new();
        for (key, _) in &env {
            assert!(
                seen.insert(key.clone()),
                "duplicate key in child env: {key}"
            );
        }
        assert_eq!(env.iter().filter(|(k, _)| k == "PATH").count(), 1);
        let no_proxy = env
            .iter()
            .find(|(k, _)| k == "NO_PROXY")
            .map(|(_, v)| v.as_str())
            .expect("NO_PROXY");
        assert!(no_proxy.split(',').any(|entry| entry == "127.0.0.1"));
        assert!(!no_proxy.ends_with(','));
    }
}

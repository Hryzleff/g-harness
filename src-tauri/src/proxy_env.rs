//! Proxy settings for spawned children.
//!
//! The app's proxy must reach `pi` and the stdio MCP servers it starts, and the
//! model gateway on loopback must never be routed through that proxy: a proxied
//! `127.0.0.1` fails in ways that look like a dead model. Both spellings of each
//! variable are emitted, because tools disagree on which one they read.

use std::collections::{HashMap, HashSet};

use crate::models::ProxyConfig;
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
#[cfg(test)]
pub fn proxy_vars(inherited: &HashMap<String, String>) -> Vec<(String, String)> {
    proxy_vars_with_config(inherited, &ProxyConfig::default())
}

/// Proxy & CA certificate overlay for a child process, merging inherited env
/// with explicit `ProxyConfig` overrides and mandatory loopback bypass.
pub fn proxy_vars_with_config(
    inherited: &HashMap<String, String>,
    cfg: &ProxyConfig,
) -> Vec<(String, String)> {
    let mut vars: Vec<(String, String)> = Vec::new();

    let http_override = cfg.http_proxy.trim();
    let https_override = cfg.https_proxy.trim();

    for key in MIRRORED_PROXY_KEYS {
        let override_val = match key {
            "HTTP_PROXY" if !http_override.is_empty() => Some(http_override.to_string()),
            "HTTPS_PROXY" if !https_override.is_empty() => Some(https_override.to_string()),
            _ => None,
        };
        if let Some(value) = override_val.or_else(|| lookup(inherited, key)) {
            vars.push((key.to_string(), value.clone()));
            vars.push((key.to_ascii_lowercase(), value));
        }
    }

    let combined_no_proxy = match (
        lookup(inherited, "NO_PROXY"),
        Some(cfg.no_proxy.trim()).filter(|s| !s.is_empty()),
    ) {
        (Some(a), Some(b)) => Some(format!("{a},{b}")),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b.to_string()),
        (None, None) => None,
    };
    let no_proxy = merge_no_proxy(combined_no_proxy.as_deref());
    vars.push(("NO_PROXY".to_string(), no_proxy.clone()));
    vars.push(("no_proxy".to_string(), no_proxy));

    let ca_path = cfg.ca_bundle_path.trim();
    if !ca_path.is_empty() {
        for var in [
            "NODE_EXTRA_CA_CERTS",
            "SSL_CERT_FILE",
            "REQUESTS_CA_BUNDLE",
            "CURL_CA_BUNDLE",
        ] {
            vars.push((var.to_string(), ca_path.to_string()));
        }
    }

    vars
}

/// Full environment overlay for a child process: the login-shell environment
/// plus the proxy overlay.
#[cfg(test)]
pub fn child_env() -> Vec<(String, String)> {
    child_env_with_config(&ProxyConfig::default())
}

/// Full environment overlay for a child process with explicit `ProxyConfig`.
pub fn child_env_with_config(cfg: &ProxyConfig) -> Vec<(String, String)> {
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
    env.extend(proxy_vars_with_config(&source, cfg));
    env
}

/// Applies proxy & custom CA bundle env/flags to an async `curl` command.
pub fn apply_proxy_to_curl_async(command: &mut tokio::process::Command, cfg: &ProxyConfig) {
    let vars = proxy_vars_with_config(&HashMap::new(), cfg);
    for (key, value) in vars {
        command.env(key, value);
    }
    let ca_path = cfg.ca_bundle_path.trim();
    if !ca_path.is_empty() {
        command.arg("--cacert").arg(ca_path);
    }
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

    #[test]
    fn proxy_vars_with_config_overrides_proxy_merges_no_proxy_and_sets_ca_vars() {
        let mut inherited = HashMap::new();
        inherited.insert("HTTPS_PROXY".to_string(), "http://old:3128".to_string());
        inherited.insert("NO_PROXY".to_string(), "legacy.local".to_string());

        let cfg = ProxyConfig {
            http_proxy: "http://corp-http:8080".into(),
            https_proxy: "http://corp-https:8443".into(),
            no_proxy: ".corp.internal".into(),
            ca_bundle_path: "C:/certs/corp-root.pem".into(),
        };
        let vars = proxy_vars_with_config(&inherited, &cfg);
        let get = |name: &str| {
            vars.iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.as_str())
        };
        assert_eq!(get("HTTP_PROXY"), Some("http://corp-http:8080"));
        assert_eq!(get("http_proxy"), Some("http://corp-http:8080"));
        assert_eq!(get("HTTPS_PROXY"), Some("http://corp-https:8443"));
        let np = get("NO_PROXY").unwrap();
        assert!(np.contains("legacy.local"));
        assert!(np.contains(".corp.internal"));
        assert!(np.contains("127.0.0.1"));
        assert_eq!(get("NODE_EXTRA_CA_CERTS"), Some("C:/certs/corp-root.pem"));
        assert_eq!(get("SSL_CERT_FILE"), Some("C:/certs/corp-root.pem"));
        assert_eq!(get("REQUESTS_CA_BUNDLE"), Some("C:/certs/corp-root.pem"));
        assert_eq!(get("CURL_CA_BUNDLE"), Some("C:/certs/corp-root.pem"));
    }
}

use std::path::{Path, PathBuf};

/// Resolves `candidate` only when its canonical target stays inside the
/// canonical `root`. Scans call this before reading any discovered file so a
/// symlink cannot pull rules, skills, or prompts from outside the owned tree.
pub fn canonical_within(root: &Path, candidate: &Path) -> Option<PathBuf> {
    let root = std::fs::canonicalize(root).ok()?;
    let candidate = std::fs::canonicalize(candidate).ok()?;
    candidate.starts_with(&root).then_some(candidate)
}

/// Env var used by the native SDKs selected through the connection protocol.
pub fn protocol_key_env(protocol: &str) -> &'static str {
    match protocol {
        "anthropic-messages" => "ANTHROPIC_API_KEY",
        "google-generative-ai" => "GEMINI_API_KEY",
        _ => "OPENAI_API_KEY",
    }
}

/// A connection is local only when its URL points at this machine.
pub fn is_local_url(base_url: &str) -> bool {
    let Ok(url) = url::Url::parse(base_url) else {
        return false;
    };
    matches!(
        url.host_str(),
        Some("localhost") | Some("127.0.0.1") | Some("::1") | Some("0.0.0.0")
    )
}

/// Masked secret fragment for the UI (`sk-…a1b2`).
pub fn mask_secret(value: &str) -> String {
    let trimmed = value.trim();
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= 6 {
        return "••••••".to_string();
    }
    let prefix: String = chars.iter().take(3).collect();
    let suffix: String = chars
        .iter()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{prefix}…{suffix}")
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
    fn canonical_within_accepts_inside_paths_and_rejects_outside_paths() {
        let root = temp_dir("gh-security-root");
        let inside = root.join("inside.txt");
        std::fs::write(&inside, "ok").unwrap();
        let outside = temp_dir("gh-security-outside");
        let outside_file = outside.join("outside.txt");
        std::fs::write(&outside_file, "no").unwrap();

        assert_eq!(
            canonical_within(&root, &inside),
            Some(std::fs::canonicalize(&inside).unwrap())
        );
        assert!(canonical_within(&root, &root).is_some());
        assert!(canonical_within(&root, &outside_file).is_none());
        assert!(
            canonical_within(&root, &root.join("missing.txt")).is_none(),
            "a path that cannot be resolved is not a readable scan entry"
        );

        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(outside);
    }

    #[test]
    fn masks_secrets_without_leaking_the_middle() {
        assert_eq!(mask_secret("sk-abcdef123456"), "sk-…3456");
        assert_eq!(mask_secret("short"), "••••••");
    }

    #[test]
    fn protocols_declare_real_key_environment_variables() {
        assert_eq!(protocol_key_env("openai-responses"), "OPENAI_API_KEY");
        assert_eq!(protocol_key_env("anthropic-messages"), "ANTHROPIC_API_KEY");
        assert_eq!(protocol_key_env("google-generative-ai"), "GEMINI_API_KEY");
        assert!(is_local_url("http://127.0.0.1:11434/v1"));
        assert!(!is_local_url("https://api.openai.com/v1"));
    }
}

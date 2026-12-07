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

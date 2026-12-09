//! The single source of truth for provider integrations. The UI mirrors these
//! IDs and labels; the spawn path reads the env var and protocol from here.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderKind {
    Custom,
    Ollama,
    OllamaCloud,
    Native,
    OAuth,
}

#[derive(Debug, Clone, Copy)]
pub struct ProviderPreset {
    pub id: &'static str,
    pub label: &'static str,
    pub kind: ProviderKind,
    /// App-private for native/OAuth (`pi-native`, `pi-oauth`), otherwise one of
    /// `models::API_PROTOCOLS`.
    pub protocol: &'static str,
    pub base_url: &'static str,
    pub env_var: Option<&'static str>,
}

pub const NATIVE_PROTOCOL: &str = "pi-native";
pub const OAUTH_PROTOCOL: &str = "pi-oauth";

pub const API_PRESETS: &[ProviderPreset] = &[
    ProviderPreset {
        id: "openai",
        label: "OpenAI",
        kind: ProviderKind::Native,
        protocol: NATIVE_PROTOCOL,
        base_url: "",
        env_var: Some("OPENAI_API_KEY"),
    },
    ProviderPreset {
        id: "anthropic",
        label: "Anthropic",
        kind: ProviderKind::Native,
        protocol: NATIVE_PROTOCOL,
        base_url: "",
        env_var: Some("ANTHROPIC_API_KEY"),
    },
    ProviderPreset {
        id: "google",
        label: "Google Gemini",
        kind: ProviderKind::Native,
        protocol: NATIVE_PROTOCOL,
        base_url: "",
        env_var: Some("GEMINI_API_KEY"),
    },
    ProviderPreset {
        id: "openrouter",
        label: "OpenRouter",
        kind: ProviderKind::Native,
        protocol: NATIVE_PROTOCOL,
        base_url: "",
        env_var: Some("OPENROUTER_API_KEY"),
    },
    ProviderPreset {
        id: "deepseek",
        label: "DeepSeek",
        kind: ProviderKind::Native,
        protocol: NATIVE_PROTOCOL,
        base_url: "",
        env_var: Some("DEEPSEEK_API_KEY"),
    },
    ProviderPreset {
        id: "mistral",
        label: "Mistral",
        kind: ProviderKind::Native,
        protocol: NATIVE_PROTOCOL,
        base_url: "",
        env_var: Some("MISTRAL_API_KEY"),
    },
    ProviderPreset {
        id: "groq",
        label: "Groq",
        kind: ProviderKind::Native,
        protocol: NATIVE_PROTOCOL,
        base_url: "",
        env_var: Some("GROQ_API_KEY"),
    },
    ProviderPreset {
        id: "xai",
        label: "xAI",
        kind: ProviderKind::Native,
        protocol: NATIVE_PROTOCOL,
        base_url: "",
        env_var: Some("XAI_API_KEY"),
    },
    ProviderPreset {
        id: "zai",
        label: "Z.AI Coding Plan",
        kind: ProviderKind::Native,
        protocol: NATIVE_PROTOCOL,
        base_url: "",
        env_var: Some("ZAI_API_KEY"),
    },
    ProviderPreset {
        id: "kimi-coding",
        label: "Kimi For Coding",
        kind: ProviderKind::Native,
        protocol: NATIVE_PROTOCOL,
        base_url: "",
        env_var: Some("KIMI_API_KEY"),
    },
    ProviderPreset {
        id: "qwen-token-plan-individual",
        label: "Qwen Token Plan (Individual)",
        kind: ProviderKind::Native,
        protocol: NATIVE_PROTOCOL,
        base_url: "",
        env_var: Some("QWEN_TOKEN_PLAN_INDIVIDUAL_API_KEY"),
    },
    ProviderPreset {
        id: "ollama",
        label: "Local Ollama",
        kind: ProviderKind::Ollama,
        protocol: "openai-completions",
        base_url: "http://127.0.0.1:11434/v1",
        env_var: None,
    },
    ProviderPreset {
        id: "ollama-cloud",
        label: "Ollama Cloud",
        kind: ProviderKind::OllamaCloud,
        protocol: "openai-completions",
        base_url: "https://ollama.com/v1",
        env_var: None,
    },
    ProviderPreset {
        id: "custom",
        label: "Custom / corporate gateway",
        kind: ProviderKind::Custom,
        protocol: "openai-completions",
        base_url: "",
        env_var: None,
    },
];

pub const OAUTH_PRESETS: &[ProviderPreset] = &[
    ProviderPreset {
        id: "openai",
        label: "ChatGPT plan",
        kind: ProviderKind::OAuth,
        protocol: OAUTH_PROTOCOL,
        base_url: "",
        env_var: None,
    },
    ProviderPreset {
        id: "openai-codex",
        label: "OpenAI Codex",
        kind: ProviderKind::OAuth,
        protocol: OAUTH_PROTOCOL,
        base_url: "",
        env_var: None,
    },
    ProviderPreset {
        id: "github-copilot",
        label: "GitHub Copilot",
        kind: ProviderKind::OAuth,
        protocol: OAUTH_PROTOCOL,
        base_url: "",
        env_var: None,
    },
    ProviderPreset {
        id: "kimi-coding",
        label: "Kimi Code",
        kind: ProviderKind::OAuth,
        protocol: OAUTH_PROTOCOL,
        base_url: "",
        env_var: None,
    },
    ProviderPreset {
        id: "xai",
        label: "SuperGrok / X Premium",
        kind: ProviderKind::OAuth,
        protocol: OAUTH_PROTOCOL,
        base_url: "",
        env_var: None,
    },
];

pub fn preset(id: &str) -> Option<&'static ProviderPreset> {
    API_PRESETS
        .iter()
        .chain(OAUTH_PRESETS.iter())
        .find(|preset| preset.id == id)
}

pub fn api_preset(id: &str) -> Option<&'static ProviderPreset> {
    API_PRESETS.iter().find(|preset| preset.id == id)
}

pub fn oauth_preset(id: &str) -> Option<&'static ProviderPreset> {
    OAUTH_PRESETS.iter().find(|preset| preset.id == id)
}

/// Selects the preset that matches the connection's auth mode. `openai`,
/// `kimi-coding` and `xai` exist as both native key and OAuth presets.
pub fn preset_for(id: &str, protocol: &str) -> Option<&'static ProviderPreset> {
    if protocol == OAUTH_PROTOCOL {
        oauth_preset(id)
    } else {
        api_preset(id)
    }
}

pub fn is_native_protocol(protocol: &str) -> bool {
    protocol == NATIVE_PROTOCOL || protocol == OAUTH_PROTOCOL
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn every_native_preset_has_a_pi_provider_and_env_var() {
        let native: Vec<_> = API_PRESETS
            .iter()
            .filter(|preset| preset.kind == ProviderKind::Native)
            .collect();
        assert_eq!(native.len(), 11);
        for preset in native {
            assert!(!preset.id.is_empty());
            assert!(preset.env_var.is_some_and(|value| !value.is_empty()));
            assert_eq!(preset.protocol, NATIVE_PROTOCOL);
            assert!(preset.base_url.is_empty(), "{}", preset.id);
        }
    }

    #[test]
    fn native_ids_match_pi_1_8() {
        let ids: BTreeSet<_> = API_PRESETS
            .iter()
            .filter(|preset| preset.kind == ProviderKind::Native)
            .map(|preset| preset.id)
            .collect();
        for expected in [
            "openai",
            "anthropic",
            "google",
            "openrouter",
            "deepseek",
            "mistral",
            "groq",
            "xai",
            "zai",
            "kimi-coding",
            "qwen-token-plan-individual",
        ] {
            assert!(ids.contains(expected), "missing {expected}");
        }
    }

    #[test]
    fn oauth_set_is_exactly_the_epic_five() {
        let ids: BTreeSet<_> = OAUTH_PRESETS.iter().map(|preset| preset.id).collect();
        assert_eq!(
            ids,
            BTreeSet::from([
                "github-copilot",
                "kimi-coding",
                "openai",
                "openai-codex",
                "xai"
            ])
        );
        for preset in OAUTH_PRESETS {
            assert_eq!(preset.protocol, OAUTH_PROTOCOL);
            assert!(preset.base_url.is_empty());
        }
    }

    #[test]
    fn ollama_endpoints_are_fixed() {
        let local = api_preset("ollama").expect("local ollama");
        assert_eq!(local.kind, ProviderKind::Ollama);
        assert_eq!(local.base_url, "http://127.0.0.1:11434/v1");
        assert_eq!(local.protocol, "openai-completions");
        assert!(local.env_var.is_none());

        let cloud = api_preset("ollama-cloud").expect("ollama cloud");
        assert_eq!(cloud.kind, ProviderKind::OllamaCloud);
        assert_eq!(cloud.base_url, "https://ollama.com/v1");
        assert_eq!(cloud.protocol, "openai-completions");
    }

    #[test]
    fn preset_for_selects_the_matching_auth_mode() {
        assert_eq!(
            preset_for("kimi-coding", NATIVE_PROTOCOL)
                .expect("kimi native")
                .kind,
            ProviderKind::Native
        );
        assert_eq!(
            preset_for("kimi-coding", OAUTH_PROTOCOL)
                .expect("kimi oauth")
                .kind,
            ProviderKind::OAuth
        );
        assert_eq!(
            preset_for("openai-codex", OAUTH_PROTOCOL)
                .expect("codex oauth")
                .kind,
            ProviderKind::OAuth
        );
        assert!(preset_for("openai-codex", NATIVE_PROTOCOL).is_none());
    }

    #[test]
    fn custom_is_the_only_advanced_preset() {
        let custom = api_preset("custom").expect("custom");
        assert_eq!(custom.kind, ProviderKind::Custom);
        assert!(custom.base_url.is_empty());
        assert!(custom.env_var.is_none());
        assert!(is_native_protocol(NATIVE_PROTOCOL));
        assert!(is_native_protocol(OAUTH_PROTOCOL));
        assert!(!is_native_protocol("openai-completions"));
    }
}

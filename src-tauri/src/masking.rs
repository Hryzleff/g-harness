use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Default)]
pub struct MaskOutcome {
    pub text: String,
    pub count: usize,
    pub rules: Vec<&'static str>,
}

/// Which categories of sensitive text are masked. `personal_id` is opt-in
/// because long digit runs are frequently ordinary business numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MaskingPolicy {
    pub secrets: bool,
    pub email: bool,
    pub phone: bool,
    pub personal_id: bool,
}

impl Default for MaskingPolicy {
    fn default() -> Self {
        Self {
            secrets: true,
            email: true,
            phone: true,
            personal_id: false,
        }
    }
}

impl MaskingPolicy {
    fn allows(&self, category: MaskCategory) -> bool {
        match category {
            MaskCategory::Secrets => self.secrets,
            MaskCategory::Email => self.email,
            MaskCategory::Phone => self.phone,
            MaskCategory::PersonalId => self.personal_id,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MaskCategory {
    Secrets,
    Email,
    Phone,
    PersonalId,
}

struct MaskRule {
    name: &'static str,
    category: MaskCategory,
    regex: Regex,
    replacement: &'static str,
}

/// Every rule is line-bounded: whitespace classes use `[^\S\r\n]`, so a rule
/// can never match across a `\n` and a streamed line stays independent.
fn rules() -> &'static Vec<MaskRule> {
    static RULES: OnceLock<Vec<MaskRule>> = OnceLock::new();
    RULES.get_or_init(|| {
        vec![
            MaskRule {
                name: "credential",
                category: MaskCategory::Secrets,
                regex: Regex::new(
                    r#"(?i)\b(password|passwd|pwd|secret|token|api[_-]?key|authorization)\b[^\S\r\n]*[:=][^\S\r\n]*("[^"\r\n]*"|'[^'\r\n]*'|[^\s,;]+)"#,
                )
                .expect("mask credential regex"),
                replacement: "${1}: ••••••",
            },
            MaskRule {
                name: "connection-string",
                category: MaskCategory::Secrets,
                regex: Regex::new(
                    r"(?i)\b(postgres(?:ql)?|mssql|sqlserver|mysql|mongodb(?:\+srv)?|redis)://[^:\s/@]+:[^@\s]+@",
                )
                .expect("mask connection regex"),
                replacement: "${1}://••••:••••@",
            },
            MaskRule {
                name: "bearer",
                category: MaskCategory::Secrets,
                regex: Regex::new(r"(?i)\bBearer[^\S\r\n]+[A-Za-z0-9._\-]+")
                    .expect("mask bearer regex"),
                replacement: "Bearer ••••••",
            },
            MaskRule {
                name: "email",
                category: MaskCategory::Email,
                regex: Regex::new(r"[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}")
                    .expect("mask email regex"),
                replacement: "•••@•••",
            },
            // The `+7`/`8` prefix is optional so a number that lost its prefix
            // to a line break is still masked; `(^|[^\d\r\n])` keeps the match
            // anchored outside longer digit runs, `\b` keeps the tail in place.
            MaskRule {
                name: "phone",
                category: MaskCategory::Phone,
                regex: Regex::new(
                    r"(?m)(^|[^\d\r\n])(?:(?:\+7|8)[^\S\r\n\-()]*)?\(?\d{3}\)?[^\S\r\n\-()]*\d{3}[^\S\r\n\-()]*\d{2}[^\S\r\n\-()]*\d{2}\b",
                )
                .expect("mask phone regex"),
                replacement: "${1}••• ••• •• ••",
            },
            MaskRule {
                name: "personal-id",
                category: MaskCategory::PersonalId,
                regex: Regex::new(r"\b\d{11,}\b").expect("mask personal id regex"),
                replacement: "••••••••",
            },
        ]
    })
}

/// Masks text with the built-in default policy. Kept as the policy-less façade
/// for callers that have no turn (and therefore no project policy); anything
/// that reaches the UI or SQLite for a turn must use [`mask_with`].
#[cfg_attr(not(test), allow(dead_code))]
pub fn mask(text: &str) -> MaskOutcome {
    mask_with(text, &MaskingPolicy::default())
}

pub fn mask_with(text: &str, policy: &MaskingPolicy) -> MaskOutcome {
    let mut output = text.to_string();
    let mut count = 0;
    let mut used = Vec::new();
    for rule in rules() {
        if !policy.allows(rule.category) {
            continue;
        }
        let matches = rule.regex.find_iter(&output).count();
        if matches > 0 {
            output = rule
                .regex
                .replace_all(&output, rule.replacement)
                .to_string();
            count += matches;
            used.push(rule.name);
        }
    }
    MaskOutcome {
        text: output,
        count,
        rules: used,
    }
}

/// Masks a token stream one complete line at a time.
///
/// A model delta can end in the middle of a secret (`"password="` then
/// `"hunter2"`), so nothing is emitted until its line is terminated. Every rule
/// is line-bounded (`[^\S\r\n]`), which makes an already-terminated line safe to
/// mask on its own: a later delta cannot change how it matches. The trailing
/// line is held back until [`StreamingMasker::finish`], because more text for it
/// may still arrive.
pub struct StreamingMasker {
    policy: MaskingPolicy,
    pending: String,
}

impl Default for StreamingMasker {
    fn default() -> Self {
        Self::new(MaskingPolicy::default())
    }
}

impl StreamingMasker {
    pub fn new(policy: MaskingPolicy) -> Self {
        Self {
            policy,
            pending: String::new(),
        }
    }

    /// Returns the newly safe text (complete lines only, already masked).
    pub fn push_delta(&mut self, delta: &str) -> String {
        self.pending.push_str(delta);
        let Some(boundary) = self.pending.rfind('\n').map(|index| index + 1) else {
            return String::new();
        };
        let tail = self.pending.split_off(boundary);
        let ready = std::mem::replace(&mut self.pending, tail);
        mask_with(&ready, &self.policy).text
    }

    /// Masks and returns whatever is still buffered.
    pub fn finish(&mut self) -> String {
        if self.pending.is_empty() {
            return String::new();
        }
        let rest = std::mem::take(&mut self.pending);
        mask_with(&rest, &self.policy).text
    }
}

/// Masks every string in a JSON value with the built-in default policy. Kept
/// for callers that genuinely have no turn (and therefore no project policy).
#[cfg_attr(not(test), allow(dead_code))]
pub fn mask_value(value: &Value) -> Value {
    mask_value_with(value, &MaskingPolicy::default())
}

/// [`mask_value`] under an explicit policy: a project can enable `personalId`
/// or disable `email`, and a persisted tool argument has to obey the same
/// categories as the live stream.
pub fn mask_value_with(value: &Value, policy: &MaskingPolicy) -> Value {
    match value {
        Value::String(text) => Value::String(mask_with(text, policy).text),
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| mask_value_with(item, policy))
                .collect(),
        ),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, value)| (key.clone(), mask_value_with(value, policy)))
                .collect(),
        ),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_credentials_and_pii() {
        let source = "dsn=postgres://user:super-secret@db:5432/app\nemail: a.sokolova@corp.local\npassword=hunter2\ntax id 77012345678901";
        let policy = MaskingPolicy {
            personal_id: true,
            ..MaskingPolicy::default()
        };
        let masked = mask_with(source, &policy);
        assert!(!masked.text.contains("super-secret"));
        assert!(!masked.text.contains("a.sokolova@corp.local"));
        assert!(!masked.text.contains("hunter2"));
        assert!(!masked.text.contains("77012345678901"));
        assert!(masked.count >= 4);
    }

    #[test]
    fn keeps_ordinary_numbers() {
        let masked = mask("Revenue 8 120 400 RUB for 2026-02-14");
        assert!(masked.text.contains("8 120 400"));
        assert!(masked.text.contains("2026-02-14"));
    }

    #[test]
    fn personal_id_is_off_by_default_and_opt_in_per_policy() {
        let text = "id 77012345678901";
        assert!(mask(text).text.contains("77012345678901"));
        let policy = MaskingPolicy {
            personal_id: true,
            ..MaskingPolicy::default()
        };
        assert!(!mask_with(text, &policy).text.contains("77012345678901"));
    }

    #[test]
    fn rules_never_cross_a_line_break() {
        let policy = MaskingPolicy {
            personal_id: true,
            ..MaskingPolicy::default()
        };
        let masked = mask_with("8\n999 123 45 67", &policy);
        assert!(masked.text.contains("8\n"), "{}", masked.text);
        assert!(!masked.text.contains("999 123 45 67"), "{}", masked.text);
    }

    #[test]
    fn disabling_secrets_keeps_the_credential_line_readable() {
        let text = "password=hunter2\ncontact a.sokolova@corp.local";
        let open = MaskingPolicy {
            secrets: false,
            ..MaskingPolicy::default()
        };
        let masked = mask_with(text, &open);
        assert!(masked.text.contains("password=hunter2"), "{}", masked.text);
        assert!(!masked.text.contains("a.sokolova@corp.local"));
        assert!(!masked.rules.contains(&"credential"));
        assert_eq!(masked.count, 1);

        let closed = mask_with(text, &MaskingPolicy::default());
        assert!(!closed.text.contains("hunter2"));
        assert!(closed.rules.contains(&"credential"));
    }

    #[test]
    fn a_secret_split_across_two_deltas_never_reaches_the_ui() {
        let mut masker = StreamingMasker::new(MaskingPolicy::default());
        assert_eq!(masker.push_delta("password="), "");
        assert_eq!(masker.push_delta("hunter2\nnext"), "password: ••••••\n");
        assert_eq!(masker.push_delta(" line"), "");
        assert_eq!(masker.finish(), "next line");
    }

    #[test]
    fn finish_is_idempotent_when_called_twice() {
        let mut masker = StreamingMasker::new(MaskingPolicy::default());
        assert_eq!(masker.push_delta("tail without newline"), "");
        assert_eq!(masker.finish(), "tail without newline");
        assert_eq!(masker.finish(), "");
    }

    #[test]
    fn masking_policy_serializes_as_camel_case() {
        let json = serde_json::to_string(&MaskingPolicy::default()).expect("serialize policy");
        assert!(json.contains("\"personalId\":false"), "{json}");
        let back: MaskingPolicy = serde_json::from_str(&json).expect("deserialize policy");
        assert_eq!(back, MaskingPolicy::default());
    }

    #[test]
    fn mask_value_obeys_the_policy_it_is_given() {
        let value = serde_json::json!({
            "email": "a.sokolova@corp.local",
            "id": "77012345678901",
            "nested": ["a.sokolova@corp.local"]
        });
        let policy = MaskingPolicy {
            email: false,
            personal_id: true,
            ..MaskingPolicy::default()
        };
        let masked = mask_value_with(&value, &policy);
        assert_eq!(masked["email"], "a.sokolova@corp.local");
        assert_eq!(masked["nested"][0], "a.sokolova@corp.local");
        assert_ne!(masked["id"], "77012345678901");

        // No policy means the built-in default: email is masked, personal ids are not.
        let default = mask_value(&value);
        assert_ne!(default["email"], "a.sokolova@corp.local");
        assert_eq!(default["id"], "77012345678901");
    }
}

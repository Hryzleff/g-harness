use std::sync::OnceLock;

use regex::Regex;
use serde_json::Value;

#[derive(Debug, Clone, Default)]
pub struct MaskOutcome {
    pub text: String,
    pub count: usize,
    pub rules: Vec<&'static str>,
}

struct MaskRule {
    name: &'static str,
    regex: Regex,
    replacement: &'static str,
}

fn rules() -> &'static Vec<MaskRule> {
    static RULES: OnceLock<Vec<MaskRule>> = OnceLock::new();
    RULES.get_or_init(|| {
        vec![
            MaskRule {
                name: "credential",
                regex: Regex::new(
                    r#"(?i)\b(password|passwd|pwd|secret|token|api[_-]?key|authorization)\b\s*[:=]\s*("[^"]*"|'[^']*'|[^\s,;]+)"#,
                )
                .expect("mask credential regex"),
                replacement: "${1}: ••••••",
            },
            MaskRule {
                name: "connection-string",
                regex: Regex::new(
                    r"(?i)\b(postgres(?:ql)?|mssql|sqlserver|mysql|mongodb(?:\+srv)?|redis)://[^:\s/@]+:[^@\s]+@",
                )
                .expect("mask connection regex"),
                replacement: "${1}://••••:••••@",
            },
            MaskRule {
                name: "bearer",
                regex: Regex::new(r"(?i)\bBearer\s+[A-Za-z0-9._\-]+")
                    .expect("mask bearer regex"),
                replacement: "Bearer ••••••",
            },
            MaskRule {
                name: "email",
                regex: Regex::new(r"[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}")
                    .expect("mask email regex"),
                replacement: "•••@•••",
            },
            MaskRule {
                name: "phone",
                regex: Regex::new(r"(?:\+7|8)[\s\-()]*\d{3}[\s\-()]*\d{3}[\s\-()]*\d{2}[\s\-()]*\d{2}")
                    .expect("mask phone regex"),
                replacement: "••• ••• •• ••",
            },
            MaskRule {
                name: "personal-id",
                regex: Regex::new(r"\b\d{11,}\b").expect("mask personal id regex"),
                replacement: "••••••••",
            },
        ]
    })
}

pub fn mask(text: &str) -> MaskOutcome {
    let mut output = text.to_string();
    let mut count = 0;
    let mut used = Vec::new();
    for rule in rules() {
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

pub fn mask_value(value: &Value) -> Value {
    match value {
        Value::String(text) => Value::String(mask(text).text),
        Value::Array(items) => Value::Array(items.iter().map(mask_value).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, value)| (key.clone(), mask_value(value)))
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
        let masked = mask(source);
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
}

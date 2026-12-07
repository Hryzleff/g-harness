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
                name: "authorization",
                category: MaskCategory::Secrets,
                // `Authorization: Bearer <token>` must be masked as a whole. Left
                // to the credential rule, the bare scheme word became the "value"
                // and the token survived in plain text.
                regex: Regex::new(
                    r"(?i)\bauthorization\b[^\S\r\n]*[:=][^\S\r\n]*(?:bearer|basic|token)?[^\S\r\n]*[^\s,;]+",
                )
                .expect("mask authorization regex"),
                replacement: "Authorization: ••••••",
            },
            MaskRule {
                name: "credential",
                category: MaskCategory::Secrets,
                regex: Regex::new(
                    r#"(?i)\b(password|passwd|pwd|secret|token|api[_-]?key)\b[^\S\r\n]*[:=][^\S\r\n]*("[^"\r\n]*"|'[^'\r\n]*'|[^\s,;]+)"#,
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
            // The `+7`/`8` prefix is mandatory: without it any ten-digit run
            // (an order number, an article code) would be masked and its original
            // lost from the persisted transcript. `(^|[^\d\r\n])` keeps the match
            // anchored outside longer digit runs, and `\b` is the digit guard on
            // the tail: after the last digit a word boundary can only exist when
            // the next character is not a word character, so another digit cannot
            // follow. That is the `(?!\d)` invariant; the `regex` crate has no
            // look-around, and `\b` is its non-consuming equivalent here. A phone
            // shape cut out of `812040012345` would lose the account number.
            MaskRule {
                name: "phone",
                category: MaskCategory::Phone,
                regex: Regex::new(
                    r"(?m)(^|[^\d\r\n])(?:\+7|8)[ \t\-()]*\(?\d{3}\)?[ \t\-()]*\d{3}[ \t\-()]*\d{2}[ \t\-()]*\d{2}\b",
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

/// Masks a token stream as it arrives.
///
/// A model delta can end in the middle of a secret (`"password="` then
/// `"hunter2"`), so a line is held back until it is terminated: every rule is
/// line-bounded (`[^\S\r\n]`), which makes an already-terminated line safe to
/// mask on its own, since a later delta cannot change how it matches.
///
/// Waiting for a `\n` alone would stall a one-line answer until the turn ends,
/// so text is also released once it is more than [`HOLD_BACK`] bytes behind the
/// end of the buffer: the tail that could still complete a token stays buffered,
/// which covers every secret the rules are meant for. A value longer than
/// [`HOLD_BACK`] can still be split by that release; that is an accepted limit,
/// not something the masker can detect without seeing the rest of the line.
pub struct StreamingMasker {
    policy: MaskingPolicy,
    pending: String,
}

/// Bytes kept back from the end of an unterminated line before [`StreamingMasker`]
/// releases the rest. Large enough to cover a realistic secret, small enough
/// that a long single-line answer still streams while it is generated.
const HOLD_BACK: usize = 256;

/// An unterminated line releases a block only after it has grown past
/// `HOLD_BACK + MIN_RELEASE`, so a release always hands the rules at least
/// `MIN_RELEASE` bytes instead of the two-byte slide that leaked values.
const MIN_RELEASE: usize = 256;

/// Words that introduce a value the rules mask. A release point may not sit
/// right after one of these: the value arrives later, and the prefix would
/// already be on screen.
const VALUE_PREFIXES: [&str; 10] = [
    "password",
    "passwd",
    "pwd",
    "secret",
    "token",
    "api_key",
    "apikey",
    "authorization",
    "bearer",
    "auth",
];

/// Characters a value can hang off. Ending a released block here means the
/// value is still to come.
const VALUE_SEPARATORS: [char; 6] = ['=', ':', '@', '/', '+', '('];

/// Chooses a release point at or before `candidate` that the masker can prove
/// is not inside a match: masking the prefix must produce exactly the prefix of
/// the masked buffer. That identity is what keeps `concat(releases) + finish`
/// equal to masking the whole text. Each retry moves one word back, and a block
/// that ends on a value prefix is moved back as well.
fn safe_release_boundary(text: &str, candidate: usize, policy: &MaskingPolicy) -> Option<usize> {
    let masked_full = mask_with(text, policy).text;
    let mut cut = char_boundary_at(text, candidate);
    // A long whitespace-free run (a base64 blob, say) has no word start to
    // retreat to; the candidate itself is the boundary then.
    let word_start = retreat_to_word_start(text, cut);
    if word_start > 0 {
        cut = word_start;
    }
    for _ in 0..8 {
        if cut == 0 {
            return None;
        }
        let prefix = &text[..cut];
        let masked_prefix = mask_with(prefix, policy).text;
        if masked_full.starts_with(&masked_prefix) && !ends_with_value_prefix(prefix) {
            return Some(cut);
        }
        let step_back = char_boundary_at(text, cut.saturating_sub(1));
        let next_word = retreat_to_word_start(text, step_back);
        cut = if next_word > 0 { next_word } else { step_back };
    }
    None
}

/// Start of the word containing (or ending at) `index`, so a cut never lands
/// inside a token.
fn retreat_to_word_start(text: &str, index: usize) -> usize {
    let mut cut = char_boundary_at(text, index);
    while cut > 0 {
        let ch = text[..cut].chars().next_back().expect("non-empty prefix");
        if ch.is_whitespace() {
            break;
        }
        cut -= ch.len_utf8();
    }
    cut
}

/// True when the block ends on something a value would complete, e.g.
/// `password = ` or `Bearer ` or `postgres://`.
fn ends_with_value_prefix(prefix: &str) -> bool {
    let trimmed = prefix.trim_end();
    if trimmed.is_empty() {
        return false;
    }
    if let Some(last) = trimmed.chars().next_back() {
        if VALUE_SEPARATORS.contains(&last) {
            return true;
        }
    }
    let last_word = trimmed
        .rsplit(|ch: char| !ch.is_alphanumeric() && ch != '_')
        .find(|word| !word.is_empty())
        .unwrap_or_default()
        .to_ascii_lowercase();
    VALUE_PREFIXES.contains(&last_word.as_str())
}

/// Greatest char boundary at or below `index`, so a release never splits a
/// multi-byte character.
fn char_boundary_at(text: &str, index: usize) -> usize {
    let mut index = index.min(text.len());
    while !text.is_char_boundary(index) {
        index -= 1;
    }
    index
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

    /// Returns the newly safe text, already masked.
    ///
    /// Complete lines are released at once: the rules are line-bounded, so a
    /// finished line cannot be re-interpreted by a later delta. An unterminated
    /// line is released only in large blocks ([`MIN_RELEASE`]) and only at a
    /// boundary the masker can prove is not inside a match, because releasing a
    /// few bytes per delta would hand the rules a fragment too short to match
    /// (`"pass"`, `"word="`, `".soko"`) and leak the rest of the value.
    pub fn push_delta(&mut self, delta: &str) -> String {
        self.pending.push_str(delta);
        let last_line_end = self.pending.rfind('\n').map_or(0, |index| index + 1);
        let mut release_to = last_line_end;

        if self.pending.len().saturating_sub(last_line_end) >= HOLD_BACK + MIN_RELEASE {
            let candidate = char_boundary_at(&self.pending, self.pending.len() - HOLD_BACK);
            if let Some(cut) = safe_release_boundary(&self.pending, candidate, &self.policy) {
                release_to = release_to.max(cut);
            }
        }

        if release_to == 0 {
            return String::new();
        }
        let tail = self.pending.split_off(release_to);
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
        let masked = mask_with("8\n+7 999 123 45 67", &policy);
        assert!(masked.text.starts_with("8\n"), "{}", masked.text);
        assert!(!masked.text.contains("999 123 45 67"), "{}", masked.text);
    }

    #[test]
    fn a_bare_ten_digit_number_survives() {
        // Without the `+7`/`8` prefix an order number is ordinary business text:
        // masking it would lose the original from the persisted transcript.
        let masked = mask("order 8120400123 shipped");
        assert!(masked.text.contains("8120400123"), "{}", masked.text);
        assert_eq!(masked.count, 0);
        // A prefixed number is still a phone.
        let prefixed = mask("call +7 999 123 45 67 now");
        assert!(
            !prefixed.text.contains("999 123 45 67"),
            "{}",
            prefixed.text
        );
        assert!(prefixed.rules.contains(&"phone"));
    }

    #[test]
    fn an_eleven_digit_account_number_survives() {
        // A run that starts with `8` and is longer than a phone is an account
        // number: the rule must not eat its first eleven digits and leave the
        // rest, or the original number is lost from the persisted transcript.
        let masked = mask("account 812040012345 debited");
        assert!(masked.text.contains("812040012345"), "{}", masked.text);
        assert!(!masked.text.contains("•••"), "{}", masked.text);
        assert_eq!(masked.count, 0, "{}", masked.text);

        // The prefixed form is still a phone: the guard only rejects a match
        // that would stop in the middle of a longer digit run.
        let prefixed = mask("call +7 999 123 45 67 now");
        assert!(
            !prefixed.text.contains("999 123 45 67"),
            "{}",
            prefixed.text
        );
        assert!(prefixed.rules.contains(&"phone"));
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
    fn a_long_single_line_streams_before_finish() {
        // A one-line answer must not stay invisible until `finish`: once the
        // unterminated tail passes `HOLD_BACK + MIN_RELEASE`, a block is released.
        let mut masker = StreamingMasker::new(MaskingPolicy::default());
        let line = "a".repeat(HOLD_BACK + MIN_RELEASE + 40);
        let first = masker.push_delta(&line);
        assert!(!first.is_empty(), "a long line must stream before finish");
        let rest = masker.finish();
        assert_eq!(format!("{first}{rest}"), line);
        assert_eq!(first.len() + rest.len(), line.len());
    }

    /// The regression the whole-block rule exists for: a three-byte delta loop
    /// used to hand the rules `"pass"`, `"word="`, `".soko"`, so the value after
    /// the fragment reached the UI raw.
    #[test]
    fn a_three_byte_stream_never_leaks_a_secret_in_any_chunk() {
        let line = concat!(
            "intro text padding so the line is long enough to force releases, and then more ",
            "padding words so the first release lands in harmless prose rather than inside a ",
            "value. password = \"hunter2\" and then a good amount of further prose to push the ",
            "secret well past the release window and back into the buffered tail again. ",
            "Authorization: Bearer sk-live-123 followed by a long run of filler words that keep ",
            "the line unterminated and force another release at a word boundary somewhere. ",
            "postgres://u:p@db.local/app is the dsn, then a.sokolova@corp.local, then a phone ",
            "number +7 (999) 123-45-67 and closing words added so the total clearly exceeds the ",
            "release threshold by a wide margin."
        );
        assert!(line.len() > 450, "fixture is {} bytes", line.len());
        let mut masker = StreamingMasker::new(MaskingPolicy::default());
        let mut out = String::new();
        for chunk in line.as_bytes().chunks(3) {
            let piece = std::str::from_utf8(chunk).expect("ascii fixture");
            let released = masker.push_delta(piece);
            for secret in [
                "hunter2",
                "sk-live-123",
                "u:p@db.local",
                "a.sokolova@corp.local",
                "+7 (999) 123-45-67",
            ] {
                assert!(
                    !released.contains(secret),
                    "chunk released {secret:?} raw: {released:?}"
                );
            }
            out.push_str(&released);
        }
        let rest = masker.finish();
        for secret in [
            "hunter2",
            "sk-live-123",
            "u:p@db.local",
            "a.sokolova@corp.local",
            "+7 (999) 123-45-67",
        ] {
            assert!(!rest.contains(secret), "finish leaked {secret:?}: {rest:?}");
        }
        out.push_str(&rest);
        assert_eq!(out, mask_with(line, &MaskingPolicy::default()).text);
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

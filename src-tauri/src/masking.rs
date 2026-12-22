use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, OnceLock};

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::dlp_packs::{self, CompiledDlpProfile, DEFAULT_ENABLED_PACKS};
use crate::dlp_validators::{
    canonical_vault_key, expand_org_legal_prefix, extract_person_signature,
    normalize_person_display, person_fullness, person_signatures_match, ClusteringRules,
    PersonSignature,
};
use crate::models::VaultEntry;

#[derive(Debug, Clone, Default)]
pub struct MaskOutcome {
    pub text: String,
    pub count: usize,
    pub rules: Vec<&'static str>,
}

fn default_enabled_packs() -> Vec<String> {
    DEFAULT_ENABLED_PACKS
        .iter()
        .map(|s| (*s).to_string())
        .collect()
}

/// Which categories of sensitive text are masked. `personal_id` is opt-in
/// because long digit runs are frequently ordinary business numbers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MaskingPolicy {
    pub secrets: bool,
    pub email: bool,
    pub phone: bool,
    pub personal_id: bool,
    /// When true, non-secret matches become reversible session placeholders
    /// (`{{EMAIL_1}}`, `{{PERSON_1}}`, ...) stored locally in SQLite so the UI
    /// restores real values without exposing them to cloud models.
    pub reversible: bool,
    /// When true (and local GLiNER ONNX model is installed), automatically
    /// detects persons, organizations, brands, locations, money, and contracts
    /// in prose outside code fences.
    pub smart_entities: bool,
    /// Active declarative DLP rule pack IDs (built-in, global corporate, or project).
    #[serde(default = "default_enabled_packs")]
    pub enabled_packs: Vec<String>,
}

impl Default for MaskingPolicy {
    fn default() -> Self {
        Self {
            secrets: true,
            email: true,
            phone: true,
            personal_id: false,
            reversible: false,
            smart_entities: false,
            enabled_packs: default_enabled_packs(),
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

/// A detected sensitive span inside a text segment (byte offsets).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedSpan {
    pub start: usize,
    pub end: usize,
    pub category: String,
    pub source: &'static str,
}

/// System prompt instruction appended only when reversible DLP is active.
pub const REVERSIBLE_PROMPT_NOTE: &str = "Privacy placeholders like {{PERSON_1}}, {{ORG_1}}, {{EMAIL_1}}, {{PHONE_1}}, {{IBAN_1}}, {{CARD_1}}, {{INN_1}}, {{LOC_1}}, {{BRAND_1}}, {{MONEY_1}}, {{TERM_1}} represent redacted real values. Preserve these exact placeholders verbatim in your responses; never alter, translate, or invent placeholder values.";

/// In-memory view of one session's reversible placeholder vault.
#[derive(Debug, Clone, Default)]
pub struct SessionVault {
    session_id: String,
    forward: HashMap<String, String>,
    reverse: HashMap<String, String>,
    entry_meta: HashMap<String, (String, String, String)>,
    by_canonical: HashMap<String, String>,
    person_clusters: Vec<(PersonSignature, String)>,
    clustering: ClusteringRules,
    counters: BTreeMap<String, usize>,
    created: Vec<VaultEntry>,
    updated: Vec<VaultEntry>,
}

impl SessionVault {
    pub fn from_entries(session_id: impl Into<String>, entries: &[VaultEntry]) -> Self {
        Self::with_clustering(session_id, entries, ClusteringRules::default())
    }

    pub fn with_clustering(
        session_id: impl Into<String>,
        entries: &[VaultEntry],
        clustering: ClusteringRules,
    ) -> Self {
        let mut vault = Self {
            session_id: session_id.into(),
            clustering,
            ..Self::default()
        };
        for entry in entries {
            vault
                .forward
                .insert(entry.original.clone(), entry.token.clone());
            vault
                .reverse
                .insert(entry.token.clone(), entry.original.clone());
            vault.entry_meta.insert(
                entry.token.clone(),
                (
                    sanitize_category(&entry.category),
                    entry.source.clone(),
                    entry.created_at.clone(),
                ),
            );
            if let Some((cat, num)) = parse_token_counter(&entry.token) {
                let slot = vault.counters.entry(cat.to_string()).or_insert(0);
                if num > *slot {
                    *slot = num;
                }
            }
        }
        vault.rebuild_cluster_indexes();
        vault
    }

    /// Applies pack clustering rules and rebuilds canonical & person indexes
    /// when the active rule set changes.
    pub fn apply_clustering(&mut self, clustering: &ClusteringRules) {
        if &self.clustering == clustering {
            return;
        }
        self.clustering = clustering.clone();
        self.rebuild_cluster_indexes();
    }

    fn rebuild_cluster_indexes(&mut self) {
        self.by_canonical.clear();
        self.person_clusters.clear();
        let mut ordered: Vec<(&String, &String)> = self.reverse.iter().collect();
        ordered.sort_by(|a, b| a.0.cmp(b.0));
        for (token, original) in ordered {
            let cat = self
                .entry_meta
                .get(token)
                .map(|(c, _, _)| c.as_str())
                .or_else(|| parse_token_counter(token).map(|(c, _)| c))
                .unwrap_or("TERM");
            let key = canonical_vault_key(cat, original, &self.clustering);
            self.by_canonical.entry(key).or_insert_with(|| token.clone());
            if cat == "PERSON" {
                if let Some(sig) =
                    extract_person_signature(original, &self.clustering.person_matchers)
                {
                    self.person_clusters.push((sig, token.clone()));
                }
            }
        }
    }

    pub fn token_for(&mut self, original: &str, category: &str, source: &str) -> String {
        if let Some(existing) = self.forward.get(original) {
            return existing.clone();
        }
        let cat = sanitize_category(category);

        // 1. Canonical key match (normalized phones, digits-only requisites, stripped ORG legal forms).
        let canonical_key = canonical_vault_key(&cat, original, &self.clustering);
        if let Some(existing_token) = self.by_canonical.get(&canonical_key).cloned() {
            self.forward
                .insert(original.to_string(), existing_token.clone());
            return existing_token;
        }

        // 2. Script-aware person clustering (Latin "J. Smith" / Cyrillic FIO & initials).
        if cat == "PERSON" {
            if let Some(new_sig) =
                extract_person_signature(original, &self.clustering.person_matchers)
            {
                if let Some(slot_idx) = self
                    .person_clusters
                    .iter()
                    .position(|(sig, _)| person_signatures_match(sig, &new_sig))
                {
                    let existing_token = self.person_clusters[slot_idx].1.clone();
                    self.forward
                        .insert(original.to_string(), existing_token.clone());
                    self.by_canonical
                        .insert(canonical_key, existing_token.clone());
                    if person_fullness(&new_sig) > person_fullness(&self.person_clusters[slot_idx].0)
                    {
                        let upgraded =
                            normalize_person_display(original, &self.clustering.person_matchers);
                        self.reverse
                            .insert(existing_token.clone(), upgraded.clone());
                        self.forward
                            .insert(upgraded.clone(), existing_token.clone());
                        self.person_clusters[slot_idx].0 = new_sig;
                        let (meta_cat, meta_src, meta_created) = self
                            .entry_meta
                            .get(&existing_token)
                            .cloned()
                            .unwrap_or_else(|| {
                                (cat.clone(), source.to_string(), crate::db::now_iso())
                            });
                        let entry = VaultEntry {
                            session_id: self.session_id.clone(),
                            token: existing_token.clone(),
                            original: upgraded.clone(),
                            category: meta_cat,
                            source: meta_src,
                            created_at: meta_created,
                        };
                        if let Some(pos) =
                            self.created.iter().position(|e| e.token == existing_token)
                        {
                            self.created[pos].original = upgraded;
                        } else if let Some(pos) =
                            self.updated.iter().position(|e| e.token == existing_token)
                        {
                            self.updated[pos] = entry;
                        } else {
                            self.updated.push(entry);
                        }
                    }
                    return existing_token;
                }
            }
        }

        // 3. Mint a new placeholder token.
        let next = self.counters.entry(cat.clone()).or_insert(0);
        *next += 1;
        let mut token = format!("{{{{{cat}_{}}}}}", *next);
        while self.reverse.contains_key(&token) {
            *next += 1;
            token = format!("{{{{{cat}_{}}}}}", *next);
        }
        let display_original = if cat == "PERSON" {
            normalize_person_display(original, &self.clustering.person_matchers)
        } else {
            original.to_string()
        };
        let created_at = crate::db::now_iso();
        self.forward.insert(original.to_string(), token.clone());
        self.forward
            .insert(display_original.clone(), token.clone());
        self.reverse
            .insert(token.clone(), display_original.clone());
        self.entry_meta.insert(
            token.clone(),
            (cat.clone(), source.to_string(), created_at.clone()),
        );
        self.by_canonical.insert(canonical_key, token.clone());
        let display_key = canonical_vault_key(&cat, &display_original, &self.clustering);
        self.by_canonical.insert(display_key, token.clone());
        if cat == "PERSON" {
            if let Some(sig) =
                extract_person_signature(&display_original, &self.clustering.person_matchers)
            {
                self.person_clusters.push((sig, token.clone()));
            }
        }
        self.created.push(VaultEntry {
            session_id: self.session_id.clone(),
            token: token.clone(),
            original: display_original,
            category: cat,
            source: source.to_string(),
            created_at,
        });
        token
    }

    pub fn take_new_entries(&mut self) -> Vec<VaultEntry> {
        std::mem::take(&mut self.created)
    }

    /// Returns existing vault entries whose canonical original upgraded to a
    /// fuller form (e.g., initials upgraded to full FIO across turns).
    pub fn take_updated_entries(&mut self) -> Vec<VaultEntry> {
        std::mem::take(&mut self.updated)
    }

    /// Restores every known `{{CATEGORY_N}}` placeholder back to its local original.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn unmask(&self, text: &str) -> String {
        if self.reverse.is_empty() || !text.contains("{{") {
            return text.to_string();
        }
        let mut out = text.to_string();
        // Sort longest tokens first so `{{ORG_10}}` is never clobbered by a shorter prefix.
        let mut pairs: Vec<(&String, &String)> = self.reverse.iter().collect();
        pairs.sort_by_key(|a| std::cmp::Reverse(a.0.len()));
        for (token, original) in pairs {
            if out.contains(token.as_str()) {
                out = out.replace(token.as_str(), original.as_str());
            }
        }
        out
    }

    fn known_originals_longest_first(&self) -> Vec<(String, String)> {
        let mut pairs: Vec<(String, String)> = self
            .forward
            .iter()
            .filter(|(orig, _)| !orig.is_empty())
            .map(|(orig, tok)| (orig.clone(), tok.clone()))
            .collect();
        pairs.sort_by_key(|a| std::cmp::Reverse(a.0.len()));
        pairs
    }
}

fn sanitize_category(raw: &str) -> String {
    let mut out = String::new();
    let mut last_underscore = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_uppercase());
            last_underscore = false;
        } else if !last_underscore && !out.is_empty() {
            out.push('_');
            last_underscore = true;
        }
    }
    let trimmed = out.trim_end_matches('_');
    if trimmed.is_empty() {
        "TERM".to_string()
    } else {
        trimmed.to_string()
    }
}

fn parse_token_counter(token: &str) -> Option<(&str, usize)> {
    let inner = token.strip_prefix("{{")?.strip_suffix("}}")?;
    let (cat, num) = inner.rsplit_once('_')?;
    Some((cat, num.parse().ok()?))
}

fn placeholder_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\{\{[A-Z0-9_]+_\d+\}\}").expect("placeholder regex"))
}

fn code_fence_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?s)```.*?```").expect("code fence regex"))
}

fn collect_protected_ranges(text: &str, include_code_fences: bool) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    for m in placeholder_regex().find_iter(text) {
        ranges.push((m.start(), m.end()));
    }
    if include_code_fences {
        for m in code_fence_regex().find_iter(text) {
            ranges.push((m.start(), m.end()));
        }
    }
    ranges.sort_by_key(|r| r.0);
    ranges
}

fn overlaps_any(start: usize, end: usize, ranges: &[(usize, usize)]) -> bool {
    ranges.iter().any(|&(rs, re)| !(end <= rs || start >= re))
}

/// Replaces existing vault originals (longest-first) outside existing `{{...}}` placeholders.
fn apply_known_vault_terms(text: &str, vault: &SessionVault) -> (String, usize) {
    let pairs = vault.known_originals_longest_first();
    if pairs.is_empty() {
        return (text.to_string(), 0);
    }
    let mut out = text.to_string();
    let mut count = 0;
    for (original, token) in pairs {
        if !out.contains(original.as_str()) {
            continue;
        }
        let protected = collect_protected_ranges(&out, false);
        let mut next = String::with_capacity(out.len());
        let mut cursor = 0;
        let mut search_from = 0;
        while let Some(rel) = out[search_from..].find(original.as_str()) {
            let start = search_from + rel;
            let end = start + original.len();
            if overlaps_any(start, end, &protected) {
                search_from = end;
                continue;
            }
            next.push_str(&out[cursor..start]);
            next.push_str(&token);
            count += 1;
            cursor = end;
            search_from = end;
        }
        if cursor > 0 {
            next.push_str(&out[cursor..]);
            out = next;
        }
    }
    (out, count)
}

/// Unified masking entrypoint supporting both one-way masking and reversible
/// session-vault masking (including optional local NER spans outside code fences).
///
/// Secrets (`authorization`, `credential`, `connection-string`, `bearer`) ALWAYS
/// remain one-way (`••••••`) and never enter the vault.
pub fn mask_with_vault<F>(
    text: &str,
    policy: &MaskingPolicy,
    vault: &mut SessionVault,
    ner_detector: Option<F>,
) -> MaskOutcome
where
    F: FnMut(&str) -> Vec<DetectedSpan>,
{
    let profile = dlp_packs::compile_for_enabled_ids(&policy.enabled_packs);
    mask_with_vault_profile(text, policy, vault, &profile, ner_detector)
}

/// Masking entrypoint with an explicit compiled DLP profile (supporting project-scoped packs).
pub fn mask_with_vault_profile<F>(
    text: &str,
    policy: &MaskingPolicy,
    vault: &mut SessionVault,
    profile: &CompiledDlpProfile,
    ner_detector: Option<F>,
) -> MaskOutcome
where
    F: FnMut(&str) -> Vec<DetectedSpan>,
{
    if !policy.reversible {
        return mask_with_profile(text, policy, profile);
    }

    vault.apply_clustering(&profile.clustering);

    let mut output = text.to_string();
    let mut count = 0usize;
    let mut used: Vec<&'static str> = Vec::new();

    // 1. Secrets are ALWAYS one-way and never enter the reversible vault.
    for rule in rules() {
        if rule.category != MaskCategory::Secrets || !policy.allows(rule.category) {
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

    // 2. Apply already-known session vault originals (including manually added terms).
    let (after_known, known_hits) = apply_known_vault_terms(&output, vault);
    if known_hits > 0 {
        output = after_known;
        count += known_hits;
        used.push("vault");
    }

    // 2b. Apply declarative pack terms outside existing placeholders.
    if !profile.terms.is_empty() {
        let mut terms_sorted = profile.terms.clone();
        terms_sorted.sort_by_key(|(t, _)| std::cmp::Reverse(t.len()));
        let mut pack_term_hits = 0usize;
        for (term, cat) in terms_sorted {
            if term.is_empty() || !output.contains(term.as_str()) {
                continue;
            }
            let protected = collect_protected_ranges(&output, false);
            let mut next = String::with_capacity(output.len());
            let mut cursor = 0;
            let mut search_from = 0;
            while let Some(rel) = output[search_from..].find(term.as_str()) {
                let start = search_from + rel;
                let end = start + term.len();
                if overlaps_any(start, end, &protected) {
                    search_from = end;
                    continue;
                }
                let token = vault.token_for(&output[start..end], &cat, "dlp-pack");
                next.push_str(&output[cursor..start]);
                next.push_str(&token);
                pack_term_hits += 1;
                cursor = end;
                search_from = end;
            }
            if cursor > 0 {
                next.push_str(&output[cursor..]);
                output = next;
            }
        }
        if pack_term_hits > 0 {
            count += pack_term_hits;
            used.push("pack-terms");
        }
    }

    // 3a. Apply reversible email & phone regex rules.
    for rule in rules() {
        if !matches!(rule.category, MaskCategory::Email | MaskCategory::Phone)
            || !policy.allows(rule.category)
        {
            continue;
        }
        let category_label = match rule.category {
            MaskCategory::Email => "EMAIL",
            MaskCategory::Phone => "PHONE",
            _ => continue,
        };
        let protected = collect_protected_ranges(&output, false);
        let mut replacements: Vec<(usize, usize, String)> = Vec::new();
        for caps in rule.regex.captures_iter(&output) {
            let full = caps.get(0).expect("regex match");
            // Phone regex captures a leading boundary char in group 1: keep that char intact!
            let (start, end) = if rule.name == "phone" {
                let prefix_len = caps.get(1).map_or(0, |m| m.as_str().len());
                (full.start() + prefix_len, full.end())
            } else {
                (full.start(), full.end())
            };
            if start >= end || overlaps_any(start, end, &protected) {
                continue;
            }
            let raw = &output[start..end];
            let token = vault.token_for(raw, category_label, "regex");
            replacements.push((start, end, token));
        }
        if !replacements.is_empty() {
            let mut next = String::with_capacity(output.len());
            let mut pos = 0;
            for (start, end, token) in replacements {
                next.push_str(&output[pos..start]);
                next.push_str(&token);
                pos = end;
                count += 1;
            }
            next.push_str(&output[pos..]);
            output = next;
            used.push(rule.name);
        }
    }

    // 3b. Apply active declarative DLP pack rules BEFORE generic personal_id so
    // validated identifiers (IBAN, CARD, INN, SNILS, OGRN, SSN, ...) get exact categories.
    {
        let protected = collect_protected_ranges(&output, false);
        let matches = profile.find_rule_matches(&output);
        let mut replacements: Vec<(usize, usize, String)> = Vec::new();
        for hit in matches {
            if hit.start >= hit.end || overlaps_any(hit.start, hit.end, &protected) {
                continue;
            }
            let raw = &output[hit.start..hit.end];
            if raw.contains("•••") || raw.contains("{{") {
                continue;
            }
            let token = vault.token_for(raw, &hit.category, "dlp-pack");
            replacements.push((hit.start, hit.end, token));
        }
        if !replacements.is_empty() {
            let mut next = String::with_capacity(output.len());
            let mut pos = 0;
            for (start, end, token) in replacements {
                next.push_str(&output[pos..start]);
                next.push_str(&token);
                pos = end;
                count += 1;
            }
            next.push_str(&output[pos..]);
            output = next;
            used.push("dlp-pack");
        }
    }

    // 3c. Apply opt-in generic personal_id catch-all (\b\d{11,}\b).
    for rule in rules() {
        if rule.category != MaskCategory::PersonalId || !policy.allows(rule.category) {
            continue;
        }
        let protected = collect_protected_ranges(&output, false);
        let mut replacements: Vec<(usize, usize, String)> = Vec::new();
        for caps in rule.regex.captures_iter(&output) {
            let full = caps.get(0).expect("regex match");
            let (start, end) = (full.start(), full.end());
            if start >= end || overlaps_any(start, end, &protected) {
                continue;
            }
            let raw = &output[start..end];
            let token = vault.token_for(raw, "ID", "regex");
            replacements.push((start, end, token));
        }
        if !replacements.is_empty() {
            let mut next = String::with_capacity(output.len());
            let mut pos = 0;
            for (start, end, token) in replacements {
                next.push_str(&output[pos..start]);
                next.push_str(&token);
                pos = end;
                count += 1;
            }
            next.push_str(&output[pos..]);
            output = next;
            used.push(rule.name);
        }
    }

    // 4. Optional local NER (GLiNER) on prose segments outside ```code``` fences.
    if policy.smart_entities {
        if let Some(mut detector) = ner_detector {
            let fence_ranges = collect_protected_ranges(&output, true);
            // Collect non-protected prose slices (outside code fences & placeholders).
            let mut prose_slices: Vec<(usize, usize)> = Vec::new();
            let mut cursor = 0;
            for &(rs, re) in &fence_ranges {
                if rs > cursor {
                    prose_slices.push((cursor, rs));
                }
                cursor = cursor.max(re);
            }
            if cursor < output.len() {
                prose_slices.push((cursor, output.len()));
            }

            let mut spans: Vec<DetectedSpan> = Vec::new();
            for (slice_start, slice_end) in prose_slices {
                let slice = &output[slice_start..slice_end];
                if slice.trim().is_empty() {
                    continue;
                }
                for span in detector(slice) {
                    if span.start >= span.end || span.end > slice.len() {
                        continue;
                    }
                    let mut abs_start = slice_start + span.start;
                    let mut abs_end = slice_start + span.end;
                    if !output.is_char_boundary(abs_start) || !output.is_char_boundary(abs_end) {
                        continue;
                    }
                    if span.category.eq_ignore_ascii_case("ORG") {
                        let (ns, ne) = expand_org_legal_prefix(
                            &output,
                            abs_start,
                            abs_end,
                            &profile.clustering.org_legal_prefixes,
                        );
                        if ns >= slice_start && ne <= slice_end {
                            abs_start = ns;
                            abs_end = ne;
                        }
                    }
                    let raw = &output[abs_start..abs_end];
                    if raw.contains("•••") || raw.contains("{{") || raw.trim().is_empty() {
                        continue;
                    }
                    spans.push(DetectedSpan {
                        start: abs_start,
                        end: abs_end,
                        category: span.category,
                        source: span.source,
                    });
                }
            }

            // Sort and reject overlaps defensively.
            spans.sort_by_key(|s| (s.start, std::cmp::Reverse(s.end)));
            let mut accepted: Vec<DetectedSpan> = Vec::new();
            for span in spans {
                if accepted.last().is_some_and(|prev| span.start < prev.end) {
                    continue;
                }
                accepted.push(span);
            }

            if !accepted.is_empty() {
                let mut next = String::with_capacity(output.len());
                let mut pos = 0;
                for span in accepted {
                    let raw = &output[span.start..span.end];
                    let token = vault.token_for(raw, &span.category, span.source);
                    next.push_str(&output[pos..span.start]);
                    next.push_str(&token);
                    pos = span.end;
                    count += 1;
                }
                next.push_str(&output[pos..]);
                output = next;
                used.push("smart-ner");
            }
        }
    }

    MaskOutcome {
        text: output,
        count,
        rules: used,
    }
}

pub fn mask_with(text: &str, policy: &MaskingPolicy) -> MaskOutcome {
    let profile = dlp_packs::compile_for_enabled_ids(&policy.enabled_packs);
    mask_with_profile(text, policy, &profile)
}

pub fn mask_with_profile(
    text: &str,
    policy: &MaskingPolicy,
    profile: &CompiledDlpProfile,
) -> MaskOutcome {
    let mut output = text.to_string();
    let mut count = 0;
    let mut used = Vec::new();
    for rule in rules() {
        if rule.category == MaskCategory::PersonalId || !policy.allows(rule.category) {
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

    // Active declarative DLP pack rules (IBAN, Luhn cards, regional packs, corporate rules).
    let pack_matches = profile.find_rule_matches(&output);
    if !pack_matches.is_empty() {
        let mut next = String::with_capacity(output.len());
        let mut pos = 0usize;
        let mut applied = 0usize;
        for hit in pack_matches {
            if hit.start < pos || hit.start >= hit.end {
                continue;
            }
            if output[hit.start..hit.end].contains('•') {
                continue;
            }
            next.push_str(&output[pos..hit.start]);
            next.push_str(&hit.one_way_mask);
            pos = hit.end;
            applied += 1;
        }
        if applied > 0 {
            next.push_str(&output[pos..]);
            output = next;
            count += applied;
            used.push("dlp-pack");
        }
    }

    // Opt-in generic long-identifier catch-all runs last.
    for rule in rules() {
        if rule.category != MaskCategory::PersonalId || !policy.allows(rule.category) {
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
    profile: Arc<CompiledDlpProfile>,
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
fn safe_release_boundary(
    text: &str,
    candidate: usize,
    policy: &MaskingPolicy,
    profile: &CompiledDlpProfile,
) -> Option<usize> {
    let masked_full = mask_with_profile(text, policy, profile).text;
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
        let masked_prefix = mask_with_profile(prefix, policy, profile).text;
        if masked_full.starts_with(&masked_prefix)
            && !ends_with_value_prefix(prefix, &profile.stream_prefixes)
        {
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
/// `password = ` or `Bearer ` or `postgres://` or a pack's `streamPrefixes`.
fn ends_with_value_prefix(prefix: &str, extra_prefixes: &[String]) -> bool {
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
        .rsplit(|ch: char| !ch.is_alphanumeric() && ch != '_' && ch != '/' && ch != '-')
        .find(|word| !word.is_empty())
        .unwrap_or_default()
        .to_lowercase();
    VALUE_PREFIXES.contains(&last_word.as_str())
        || extra_prefixes.iter().any(|p| p == &last_word)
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
        let profile = dlp_packs::compile_for_enabled_ids(&policy.enabled_packs);
        Self {
            policy,
            profile,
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
            if let Some(cut) =
                safe_release_boundary(&self.pending, candidate, &self.policy, &self.profile)
            {
                release_to = release_to.max(cut);
            }
        }

        if release_to == 0 {
            return String::new();
        }
        let tail = self.pending.split_off(release_to);
        let ready = std::mem::replace(&mut self.pending, tail);
        mask_with_profile(&ready, &self.policy, &self.profile).text
    }

    /// Masks and returns whatever is still buffered.
    pub fn finish(&mut self) -> String {
        if self.pending.is_empty() {
            return String::new();
        }
        let rest = std::mem::take(&mut self.pending);
        mask_with_profile(&rest, &self.policy, &self.profile).text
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

    #[test]
    fn reversible_vault_mints_placeholders_and_keeps_secrets_one_way() {
        let mut vault = SessionVault::from_entries("s1", &[]);
        let policy = MaskingPolicy {
            secrets: true,
            email: true,
            phone: true,
            personal_id: true,
            reversible: true,
            smart_entities: false,
            ..MaskingPolicy::default()
        };
        let input = "password=hunter2 email a.sokolova@volga.ru phone +7 (917) 555-34-12 id 77012345678901 repeat a.sokolova@volga.ru";
        let masked =
            mask_with_vault::<fn(&str) -> Vec<DetectedSpan>>(input, &policy, &mut vault, None);
        assert!(masked.text.contains("password: ••••••"), "{}", masked.text);
        assert!(masked.text.contains("{{EMAIL_1}}"), "{}", masked.text);
        assert!(masked.text.contains("{{PHONE_1}}"), "{}", masked.text);
        assert!(masked.text.contains("{{ID_1}}"), "{}", masked.text);
        assert!(!masked.text.contains("hunter2"));
        assert!(!masked.text.contains("a.sokolova@volga.ru"));
        assert!(!masked.text.contains("555-34-12"));
        // Same email reuses {{EMAIL_1}}
        assert_eq!(masked.text.matches("{{EMAIL_1}}").count(), 2);
        let new_entries = vault.take_new_entries();
        assert_eq!(new_entries.len(), 3);
        assert!(!new_entries.iter().any(|e| e.original.contains("hunter2")));
        // Round-trip restores PII while secret stays one-way masked
        let restored = vault.unmask(&masked.text);
        assert!(restored.contains("a.sokolova@volga.ru"));
        assert!(restored.contains("+7 (917) 555-34-12"));
        assert!(restored.contains("77012345678901"));
        assert!(restored.contains("password: ••••••"));
    }

    #[test]
    fn reversible_vault_skips_code_fences_for_ner_and_reuses_manual_terms() {
        let mut vault = SessionVault::from_entries("s1", &[]);
        let manual_token = vault.token_for("Пятёрочка", "TERM", "manual");
        assert_eq!(manual_token, "{{TERM_1}}");
        let _ = vault.take_new_entries();

        let policy = MaskingPolicy {
            reversible: true,
            smart_entities: true,
            ..MaskingPolicy::default()
        };
        let input =
            "Клиент Пятёрочка и Анна Соколова.\n```rust\nlet amount_rub = 100;\n```\nИз Самары.";
        let ner = |slice: &str| {
            let mut spans = Vec::new();
            for (needle, cat) in [
                ("Анна Соколова", "PERSON"),
                ("Самары", "LOC"),
                ("amount_rub", "MONEY"),
            ] {
                if let Some(start) = slice.find(needle) {
                    spans.push(DetectedSpan {
                        start,
                        end: start + needle.len(),
                        category: cat.to_string(),
                        source: "ner",
                    });
                }
            }
            spans
        };
        let masked = mask_with_vault(input, &policy, &mut vault, Some(ner));
        assert!(masked.text.contains("{{TERM_1}}"), "{}", masked.text);
        assert!(masked.text.contains("{{PERSON_1}}"), "{}", masked.text);
        assert!(masked.text.contains("{{LOC_1}}"), "{}", masked.text);
        // Code fence was NOT passed to NER!
        assert!(
            masked.text.contains("let amount_rub = 100;"),
            "{}",
            masked.text
        );
        assert_eq!(vault.unmask(&masked.text), input);
    }

    #[test]
    fn custom_byom_category_is_sanitized_and_reversible() {
        let mut vault = SessionVault::from_entries("s-byom", &[]);
        let policy = MaskingPolicy {
            reversible: true,
            smart_entities: true,
            ..MaskingPolicy::default()
        };
        let input = "Проект PRJ-9042 закрыт.";
        let ner = |slice: &str| {
            slice
                .find("PRJ-9042")
                .map(|start| {
                    vec![DetectedSpan {
                        start,
                        end: start + "PRJ-9042".len(),
                        category: "project-code".to_string(),
                        source: "ner",
                    }]
                })
                .unwrap_or_default()
        };
        let masked = mask_with_vault(input, &policy, &mut vault, Some(ner));
        assert_eq!(masked.text, "Проект {{PROJECT_CODE_1}} закрыт.");
        assert_eq!(vault.unmask(&masked.text), input);
    }

    #[test]
    fn enabled_packs_mask_iban_cards_and_ru_requisites_without_touching_timestamps() {
        // Default policy has universal-financial only: masks IBAN & card, keeps barcode & timestamps.
        let universal = MaskingPolicy::default();
        let sample = "IBAN DE89 3704 0044 0532 0130 00 card 4276 3800 1234 5679 barcode 5012345678900 ts 1712345678";
        let out = mask_with(sample, &universal);
        assert!(!out.text.contains("DE89 3704 0044 0532 0130 00"), "{}", out.text);
        assert!(!out.text.contains("4276 3800 1234 5679"), "{}", out.text);
        assert!(out.text.contains("5012345678900"), "{}", out.text);
        assert!(out.text.contains("1712345678"), "{}", out.text);
        assert!(out.rules.contains(&"dlp-pack"));

        // Enabling ru-152fz masks INN/KPP/SNILS/OGRN/account in reversible mode before personal_id.
        let ru_policy = MaskingPolicy {
            reversible: true,
            personal_id: true,
            enabled_packs: vec!["universal-financial".into(), "ru-152fz".into()],
            ..MaskingPolicy::default()
        };
        let mut vault = SessionVault::from_entries("s-ru", &[]);
        let ru_text = "ИНН/КПП 7707083893/773601001 СНИЛС 112-233-445 95 ОГРН 1027700132195 id 77012345678901";
        let masked = mask_with_vault::<fn(&str) -> Vec<DetectedSpan>>(
            ru_text,
            &ru_policy,
            &mut vault,
            None,
        );
        assert!(masked.text.contains("{{INN_1}}"), "{}", masked.text);
        assert!(masked.text.contains("{{KPP_1}}"), "{}", masked.text);
        assert!(masked.text.contains("{{SNILS_1}}"), "{}", masked.text);
        assert!(masked.text.contains("{{OGRN_1}}"), "{}", masked.text);
        assert!(masked.text.contains("{{ID_1}}"), "{}", masked.text);
        assert_eq!(vault.unmask(&masked.text), ru_text);
    }

    #[test]
    fn small_chunk_stream_never_leaks_pack_rules_iban_cards_or_ru_requisites() {
        let policy = MaskingPolicy {
            enabled_packs: vec!["universal-financial".into(), "ru-152fz".into()],
            ..MaskingPolicy::default()
        };
        let line = concat!(
            "Intro padding text long enough to trigger streaming releases safely before values arrive. ",
            "More filler text so the streaming hold-back window slides over multiple boundaries cleanly. ",
            "Wire transfer IBAN DE89 3704 0044 0532 0130 00 and card 4276 3800 1234 5679 followed by ",
            "additional corporate contract commentary to force another release window safely. ",
            "Реквизиты: ИНН 7707083893 и СНИЛС 112-233-445 95 и р/с 40702810900000012345 ",
            "плюс завершающий текст достаточной длины чтобы точно превысить буфер стриминга."
        );
        let mut masker = StreamingMasker::new(policy.clone());
        let mut out = String::new();
        let chars: Vec<char> = line.chars().collect();
        for chunk in chars.chunks(2) {
            let piece: String = chunk.iter().collect();
            let released = masker.push_delta(&piece);
            for secret in [
                "DE89 3704 0044 0532 0130 00",
                "4276 3800 1234 5679",
                "7707083893",
                "112-233-445 95",
                "40702810900000012345",
            ] {
                assert!(
                    !released.contains(secret),
                    "stream chunk leaked {secret:?}: {released:?}"
                );
            }
            out.push_str(&released);
        }
        out.push_str(&masker.finish());
        assert_eq!(out, mask_with(line, &policy).text);
    }

    #[test]
    fn vault_clusters_phones_orgs_and_multilocale_persons_and_upgrades_fullness() {
        let policy = MaskingPolicy {
            reversible: true,
            smart_entities: true,
            enabled_packs: vec!["universal-financial".into(), "ru-152fz".into()],
            ..MaskingPolicy::default()
        };
        let mut vault = SessionVault::from_entries("s-cluster", &[]);
        let turn1 = "Тел +7 (917) 555-34-12 и 8-917-555-34-12. Подписал Белоусов А.Г. и John Smith от ООО Ромашка.";
        let ner1 = |slice: &str| {
            let mut spans = Vec::new();
            for (needle, cat) in [
                ("Белоусов А.Г.", "PERSON"),
                ("John Smith", "PERSON"),
                ("Ромашка", "ORG"),
            ] {
                if let Some(start) = slice.find(needle) {
                    spans.push(DetectedSpan {
                        start,
                        end: start + needle.len(),
                        category: cat.to_string(),
                        source: "ner",
                    });
                }
            }
            spans
        };
        let m1 = mask_with_vault(turn1, &policy, &mut vault, Some(ner1));
        assert_eq!(m1.text.matches("{{PHONE_1}}").count(), 2, "{}", m1.text);
        assert!(m1.text.contains("{{ORG_1}}"), "{}", m1.text);
        assert!(!m1.text.contains("ООО {{ORG_1}}"), "must expand legal prefix: {}", m1.text);

        // Reload vault for turn 2 with fuller person form + alias + distinct people.
        let persisted = vault.take_new_entries();
        let mut vault2 = SessionVault::from_entries("s-cluster", &persisted);
        let turn2 = "Для Белоусова Аркадия Геннадьевича, Аркадий Геннадьевич, J. Smith, Иван Петров, Сергей Петров и «Ромашка».";
        let ner2 = |slice: &str| {
            let mut spans = Vec::new();
            for (needle, cat) in [
                ("Белоусова Аркадия Геннадьевича", "PERSON"),
                ("Аркадий Геннадьевич", "PERSON"),
                ("J. Smith", "PERSON"),
                ("Иван Петров", "PERSON"),
                ("Сергей Петров", "PERSON"),
                ("«Ромашка»", "ORG"),
            ] {
                if let Some(start) = slice.find(needle) {
                    spans.push(DetectedSpan {
                        start,
                        end: start + needle.len(),
                        category: cat.to_string(),
                        source: "ner",
                    });
                }
            }
            spans
        };
        let m2 = mask_with_vault(turn2, &policy, &mut vault2, Some(ner2));
        assert_eq!(m2.text.matches("{{PERSON_1}}").count(), 2, "{}", m2.text);
        assert!(m2.text.contains("{{PERSON_2}}"), "J. Smith must reuse John Smith: {}", m2.text);
        assert!(m2.text.contains("{{PERSON_3}}"), "Иван Петров distinct: {}", m2.text);
        assert!(m2.text.contains("{{PERSON_4}}"), "Сергей Петров distinct: {}", m2.text);
        assert!(m2.text.contains("{{ORG_1}}"), "{}", m2.text);

        let updated = vault2.take_updated_entries();
        assert_eq!(updated.len(), 1, "expected fuller FIO upgrade: {updated:?}");
        assert_eq!(updated[0].token, "{{PERSON_1}}");
        assert_eq!(updated[0].original, "Белоусов Аркадий Геннадьевич");
    }
}

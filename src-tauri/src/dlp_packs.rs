//! Declarative, 3-tier corporate DLP rule packs (`DlpPack` v1).
//!
//! Layers built-in packs (`universal-financial`, `ru-152fz`, `eu-gdpr`, `us-pii`)
//! with global corporate packs (`<config_dir>/dlp/packs/*.json`) and project packs
//! (`<project_folder>/.g-harness/dlp-packs/*.json`) into a compiled, cached
//! [`CompiledDlpProfile`].

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};

use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};

use crate::dlp_validators::{
    expand_org_legal_prefix, validate_candidate, ClusteringRules, PersonMatcherKind,
    PhoneNormalizerKind, ValidatorKind,
};
use crate::error::AppError;
use crate::masking::DetectedSpan;
use crate::security;

pub const DLP_PACK_SCHEMA_VERSION: u32 = 1;
pub const DEFAULT_ENABLED_PACKS: &[&str] = &["universal-financial"];

const MAX_PATTERN_BYTES: usize = 2048;
const MAX_REGEX_SIZE_LIMIT: usize = 2 * 1024 * 1024;
const MAX_PACK_FILE_BYTES: u64 = 512 * 1024;

const BUILTIN_PACK_JSONS: &[&str] = &[
    include_str!("dlp_packs/universal-financial.json"),
    include_str!("dlp_packs/ru-152fz.json"),
    include_str!("dlp_packs/eu-gdpr.json"),
    include_str!("dlp_packs/us-pii.json"),
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DlpRuleSpec {
    pub id: String,
    pub category: String,
    pub pattern: String,
    #[serde(default)]
    pub capture_group: usize,
    #[serde(default)]
    pub validator: ValidatorKind,
    #[serde(default = "default_rule_priority")]
    pub priority: i32,
    #[serde(default = "default_one_way_mask")]
    pub one_way_mask: String,
    #[serde(default)]
    pub stream_prefixes: Vec<String>,
}

fn default_rule_priority() -> i32 {
    50
}

fn default_one_way_mask() -> String {
    "••••••".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DlpTermSpec {
    pub term: String,
    #[serde(default = "default_term_category")]
    pub category: String,
}

fn default_term_category() -> String {
    "TERM".to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct DlpPackClustering {
    pub digits_only_categories: Vec<String>,
    pub phone_normalizer: PhoneNormalizerKind,
    pub person_matchers: Vec<PersonMatcherKind>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DlpPack {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_region")]
    pub region: String,
    #[serde(default)]
    pub rules: Vec<DlpRuleSpec>,
    #[serde(default)]
    pub prose_rules: Vec<DlpRuleSpec>,
    #[serde(default)]
    pub terms: Vec<DlpTermSpec>,
    #[serde(default)]
    pub ner_stop_words: Vec<String>,
    #[serde(default)]
    pub ner_stop_prefixes: Vec<String>,
    #[serde(default)]
    pub ner_ignore_digits_in_categories: Vec<String>,
    #[serde(default)]
    pub org_legal_prefixes: Vec<String>,
    #[serde(default)]
    pub clustering: DlpPackClustering,
}

fn default_region() -> String {
    "custom".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DlpPackInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub region: String,
    pub scope: String,
    pub enabled: bool,
    pub rules_count: usize,
    pub terms_count: usize,
    pub stop_words_count: usize,
    pub editable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleMatch {
    pub start: usize,
    pub end: usize,
    pub category: String,
    pub rule_id: String,
    pub one_way_mask: String,
}

#[derive(Debug)]
struct CompiledRule {
    id: String,
    category: String,
    regex: Regex,
    capture_group: usize,
    validator: ValidatorKind,
    priority: i32,
    one_way_mask: String,
}

#[derive(Debug, Default)]
pub struct CompiledDlpProfile {
    rules: Vec<CompiledRule>,
    prose_rules: Vec<CompiledRule>,
    stop_words_exact: HashSet<String>,
    stop_words_stemmed: HashSet<String>,
    stop_prefixes: HashSet<String>,
    ignore_digits_categories: HashSet<String>,
    pub clustering: ClusteringRules,
    pub stream_prefixes: Vec<String>,
    pub terms: Vec<(String, String)>,
}

struct DiscoveredPack {
    scope: &'static str,
    pack: DlpPack,
}

#[derive(Default)]
struct GlobalPackCache {
    global_packs: Vec<DlpPack>,
    compiled_by_key: HashMap<String, Arc<CompiledDlpProfile>>,
}

static BUILTIN_PACKS: OnceLock<Vec<DlpPack>> = OnceLock::new();
static GLOBAL_CACHE: OnceLock<RwLock<GlobalPackCache>> = OnceLock::new();

fn cache() -> &'static RwLock<GlobalPackCache> {
    GLOBAL_CACHE.get_or_init(|| RwLock::new(GlobalPackCache::default()))
}

pub fn builtin_packs() -> &'static [DlpPack] {
    BUILTIN_PACKS.get_or_init(|| {
        BUILTIN_PACK_JSONS
            .iter()
            .map(|raw| parse_and_validate_pack(raw).expect("built-in DLP pack JSON must be valid"))
            .collect()
    })
}

fn is_valid_pack_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        && !id.starts_with('-')
        && !id.ends_with('-')
}

fn compile_safe_rule(spec: &DlpRuleSpec) -> Result<CompiledRule, AppError> {
    let id = spec.id.trim();
    if id.is_empty() {
        return Err(AppError::Other("DLP rule id cannot be empty".into()));
    }
    let category = spec.category.trim().to_ascii_uppercase();
    if category.is_empty() {
        return Err(AppError::Other(format!(
            "DLP rule '{id}' category cannot be empty"
        )));
    }
    if spec.pattern.is_empty() || spec.pattern.len() > MAX_PATTERN_BYTES {
        return Err(AppError::Other(format!(
            "DLP rule '{id}' pattern must be 1..={MAX_PATTERN_BYTES} bytes"
        )));
    }
    if spec.pattern.contains('\n')
        || spec.pattern.contains('\r')
        || spec.pattern.contains("(?s")
        || spec.pattern.contains("(?is")
        || spec.pattern.contains("(?ms")
        || spec.pattern.contains("(?ims")
    {
        return Err(AppError::Other(format!(
            "DLP rule '{id}' must be line-bounded (dot-all (?s) and raw newlines are disallowed)"
        )));
    }
    let regex = RegexBuilder::new(&spec.pattern)
        .size_limit(MAX_REGEX_SIZE_LIMIT)
        .build()
        .map_err(|err| AppError::Other(format!("DLP rule '{id}' has invalid regex: {err}")))?;
    if spec.capture_group >= regex.captures_len() {
        return Err(AppError::Other(format!(
            "DLP rule '{id}' captureGroup {} is out of bounds (pattern has {} groups)",
            spec.capture_group,
            regex.captures_len().saturating_sub(1)
        )));
    }
    Ok(CompiledRule {
        id: id.to_string(),
        category,
        regex,
        capture_group: spec.capture_group,
        validator: spec.validator,
        priority: spec.priority,
        one_way_mask: if spec.one_way_mask.is_empty() {
            default_one_way_mask()
        } else {
            spec.one_way_mask.clone()
        },
    })
}

/// Parses and strictly validates a declarative DLP pack JSON document.
pub fn parse_and_validate_pack(raw_json: &str) -> Result<DlpPack, AppError> {
    let mut pack: DlpPack = serde_json::from_str(raw_json)
        .map_err(|err| AppError::Other(format!("Invalid DLP pack JSON: {err}")))?;
    if pack.schema_version != DLP_PACK_SCHEMA_VERSION {
        return Err(AppError::Other(format!(
            "Unsupported DLP pack schemaVersion {} (expected {DLP_PACK_SCHEMA_VERSION})",
            pack.schema_version
        )));
    }
    pack.id = pack.id.trim().to_ascii_lowercase();
    if !is_valid_pack_id(&pack.id) {
        return Err(AppError::Other(format!(
            "Invalid DLP pack id '{}': use lowercase ASCII letters, digits, '-' or '_'",
            pack.id
        )));
    }
    pack.name = pack.name.trim().to_string();
    if pack.name.is_empty() {
        return Err(AppError::Other("DLP pack name cannot be empty".into()));
    }
    for rule in &pack.rules {
        compile_safe_rule(rule)?;
    }
    for rule in &pack.prose_rules {
        compile_safe_rule(rule)?;
    }
    Ok(pack)
}

fn global_packs_dir(config_dir: &Path) -> PathBuf {
    config_dir.join("dlp").join("packs")
}

fn project_packs_dir(folder: &Path) -> PathBuf {
    folder.join(".g-harness").join("dlp-packs")
}

fn scan_packs_dir(dir: &Path) -> Vec<DlpPack> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
        .collect();
    files.sort();
    let mut packs = Vec::new();
    for file in files {
        let Some(safe) = security::canonical_within(dir, &file) else {
            continue;
        };
        let Ok(meta) = std::fs::metadata(&safe) else {
            continue;
        };
        if !meta.is_file() || meta.len() > MAX_PACK_FILE_BYTES {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(&safe) else {
            continue;
        };
        if let Ok(pack) = parse_and_validate_pack(&raw) {
            packs.push(pack);
        }
    }
    packs
}

/// Reloads global custom packs from `<config_dir>/dlp/packs/*.json` into the
/// shared cache and clears memoized compiled profiles.
pub fn sync_global_packs(config_dir: &Path) {
    let loaded = scan_packs_dir(&global_packs_dir(config_dir));
    if let Ok(mut guard) = cache().write() {
        guard.global_packs = loaded;
        guard.compiled_by_key.clear();
    }
}

fn discover_all_packs(config_dir: &Path, project_folders: &[String]) -> Vec<DiscoveredPack> {
    let mut by_id: BTreeMap<String, DiscoveredPack> = BTreeMap::new();
    for pack in builtin_packs() {
        by_id.insert(
            pack.id.clone(),
            DiscoveredPack {
                scope: "builtin",
                pack: pack.clone(),
            },
        );
    }
    for pack in scan_packs_dir(&global_packs_dir(config_dir)) {
        if builtin_packs().iter().any(|b| b.id == pack.id) {
            continue;
        }
        by_id.insert(
            pack.id.clone(),
            DiscoveredPack {
                scope: "global",
                pack,
            },
        );
    }
    for folder in project_folders {
        for pack in scan_packs_dir(&project_packs_dir(Path::new(folder))) {
            if builtin_packs().iter().any(|b| b.id == pack.id) {
                continue;
            }
            by_id.insert(
                pack.id.clone(),
                DiscoveredPack {
                    scope: "project",
                    pack,
                },
            );
        }
    }
    // Stable UI ordering: universal-financial first, then built-ins, then global, then project.
    let mut out: Vec<DiscoveredPack> = by_id.into_values().collect();
    fn pack_rank(d: &DiscoveredPack) -> (u8, &str) {
        if d.pack.id == "universal-financial" {
            (0, &d.pack.id)
        } else {
            match d.scope {
                "builtin" => (1, &d.pack.id),
                "global" => (2, &d.pack.id),
                _ => (3, &d.pack.id),
            }
        }
    }
    out.sort_by(|a, b| pack_rank(a).cmp(&pack_rank(b)));
    out
}

fn to_pack_info(scope: &str, pack: &DlpPack, enabled: bool) -> DlpPackInfo {
    DlpPackInfo {
        id: pack.id.clone(),
        name: pack.name.clone(),
        description: pack.description.clone(),
        region: pack.region.clone(),
        scope: scope.to_string(),
        enabled,
        rules_count: pack.rules.len() + pack.prose_rules.len(),
        terms_count: pack.terms.len(),
        stop_words_count: pack.ner_stop_words.len(),
        editable: scope != "builtin",
    }
}

pub fn list_packs(
    config_dir: &Path,
    project_folders: &[String],
    enabled_ids: &[String],
) -> Vec<DlpPackInfo> {
    let enabled_set: HashSet<&str> = enabled_ids.iter().map(String::as_str).collect();
    discover_all_packs(config_dir, project_folders)
        .into_iter()
        .map(|d| {
            let enabled = enabled_set.contains(d.pack.id.as_str());
            to_pack_info(d.scope, &d.pack, enabled)
        })
        .collect()
}

pub fn save_custom_pack(
    config_dir: &Path,
    project_folder: Option<&Path>,
    raw_json: &str,
) -> Result<DlpPackInfo, AppError> {
    let pack = parse_and_validate_pack(raw_json)?;
    if builtin_packs().iter().any(|b| b.id == pack.id) {
        return Err(AppError::Other(format!(
            "Pack ID '{}' is reserved for a built-in pack; use a custom ID",
            pack.id
        )));
    }
    let (target_dir, scope) = match project_folder {
        Some(folder) => (project_packs_dir(folder), "project"),
        None => (global_packs_dir(config_dir), "global"),
    };
    std::fs::create_dir_all(&target_dir)?;
    let path = target_dir.join(format!("{}.json", pack.id));
    let pretty = serde_json::to_string_pretty(&pack)?;
    crate::skills::atomic_write(&path, &pretty)?;
    if scope == "global" {
        sync_global_packs(config_dir);
    }
    Ok(to_pack_info(scope, &pack, false))
}

pub fn delete_custom_pack(
    config_dir: &Path,
    project_folder: Option<&Path>,
    pack_id: &str,
) -> Result<(), AppError> {
    let id = pack_id.trim().to_ascii_lowercase();
    if !is_valid_pack_id(&id) {
        return Err(AppError::Other(format!("Invalid DLP pack id '{pack_id}'")));
    }
    if builtin_packs().iter().any(|b| b.id == id) {
        return Err(AppError::Other(format!(
            "Built-in DLP pack '{id}' cannot be deleted; disable it instead"
        )));
    }
    let mut removed = false;
    if let Some(folder) = project_folder {
        let p = project_packs_dir(folder).join(format!("{id}.json"));
        if p.is_file() {
            std::fs::remove_file(&p)?;
            removed = true;
        }
    }
    let global_p = global_packs_dir(config_dir).join(format!("{id}.json"));
    if project_folder.is_none() && global_p.is_file() {
        std::fs::remove_file(&global_p)?;
        sync_global_packs(config_dir);
        removed = true;
    }
    if !removed {
        return Err(AppError::Other(format!("Custom DLP pack '{id}' not found")));
    }
    Ok(())
}

pub fn export_pack_json(
    config_dir: &Path,
    project_folders: &[String],
    pack_id: &str,
) -> Result<String, AppError> {
    let id = pack_id.trim().to_ascii_lowercase();
    let found = discover_all_packs(config_dir, project_folders)
        .into_iter()
        .find(|d| d.pack.id == id)
        .ok_or_else(|| AppError::Other(format!("DLP pack '{pack_id}' not found")))?;
    Ok(serde_json::to_string_pretty(&found.pack)?)
}

/// Returns non-builtin packs relevant to a project bundle export (project custom
/// packs + any global custom packs referenced by `enabled_ids`).
pub fn collect_bundle_packs(
    config_dir: &Path,
    enabled_ids: &[String],
    project_folders: &[String],
) -> Vec<DlpPack> {
    let enabled_set: HashSet<&str> = enabled_ids.iter().map(String::as_str).collect();
    discover_all_packs(config_dir, project_folders)
        .into_iter()
        .filter(|d| {
            d.scope == "project" || (d.scope == "global" && enabled_set.contains(d.pack.id.as_str()))
        })
        .map(|d| d.pack)
        .collect()
}

fn compile_packs(packs: &[&DlpPack]) -> CompiledDlpProfile {
    let mut rules = Vec::new();
    let mut prose_rules = Vec::new();
    let mut stop_words_exact = HashSet::new();
    let mut stop_words_stemmed = HashSet::new();
    let mut stop_prefixes = HashSet::new();
    let mut ignore_digits_categories = HashSet::new();
    let mut digits_only_categories = HashSet::new();
    let mut org_legal_prefixes = Vec::new();
    let mut org_prefix_seen = HashSet::new();
    let mut person_matchers = Vec::new();
    let mut phone_normalizer = PhoneNormalizerKind::DigitsOnly;
    let mut stream_prefixes = Vec::new();
    let mut stream_prefix_seen = HashSet::new();
    let mut terms = Vec::new();

    for pack in packs {
        for spec in &pack.rules {
            if let Ok(compiled) = compile_safe_rule(spec) {
                rules.push(compiled);
            }
            for pfx in &spec.stream_prefixes {
                let low = pfx.trim().to_lowercase();
                if !low.is_empty() && stream_prefix_seen.insert(low.clone()) {
                    stream_prefixes.push(low);
                }
            }
        }
        for spec in &pack.prose_rules {
            if let Ok(compiled) = compile_safe_rule(spec) {
                prose_rules.push(compiled);
            }
        }
        for term in &pack.terms {
            let t = term.term.trim();
            if !t.is_empty() {
                let cat = term.category.trim().to_ascii_uppercase();
                terms.push((
                    t.to_string(),
                    if cat.is_empty() {
                        "TERM".to_string()
                    } else {
                        cat
                    },
                ));
            }
        }
        for sw in &pack.ner_stop_words {
            let norm = normalize_stop_phrase(sw);
            if !norm.is_empty() {
                stop_words_exact.insert(norm.clone());
                let stemmed = stem_stop_phrase(&norm);
                if !stemmed.is_empty() {
                    stop_words_stemmed.insert(stemmed);
                }
            }
        }
        for sp in &pack.ner_stop_prefixes {
            let norm = normalize_stop_phrase(sp);
            if !norm.is_empty() {
                stop_prefixes.insert(norm);
            }
        }
        for cat in &pack.ner_ignore_digits_in_categories {
            let c = cat.trim().to_ascii_uppercase();
            if !c.is_empty() {
                ignore_digits_categories.insert(c);
            }
        }
        for pfx in &pack.org_legal_prefixes {
            let trimmed = pfx.trim();
            let key = trimmed.to_lowercase();
            if !trimmed.is_empty() && org_prefix_seen.insert(key) {
                org_legal_prefixes.push(trimmed.to_string());
            }
        }
        for cat in &pack.clustering.digits_only_categories {
            let c = cat.trim().to_ascii_uppercase();
            if !c.is_empty() {
                digits_only_categories.insert(c);
            }
        }
        if pack.clustering.phone_normalizer == PhoneNormalizerKind::Ru8To7 {
            phone_normalizer = PhoneNormalizerKind::Ru8To7;
        }
        for matcher in &pack.clustering.person_matchers {
            if !person_matchers.contains(matcher) {
                person_matchers.push(*matcher);
            }
        }
    }

    CompiledDlpProfile {
        rules,
        prose_rules,
        stop_words_exact,
        stop_words_stemmed,
        stop_prefixes,
        ignore_digits_categories,
        clustering: ClusteringRules {
            digits_only_categories,
            org_legal_prefixes,
            phone_normalizer,
            person_matchers,
        },
        stream_prefixes,
        terms,
    }
}

/// Fast cached compilation over built-in + synced global packs.
pub fn compile_for_enabled_ids(enabled_ids: &[String]) -> Arc<CompiledDlpProfile> {
    let mut sorted: Vec<String> = enabled_ids
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    sorted.sort();
    sorted.dedup();
    let key = sorted.join(",");

    if let Ok(guard) = cache().read() {
        if let Some(hit) = guard.compiled_by_key.get(&key) {
            return Arc::clone(hit);
        }
    }

    let enabled_set: HashSet<&str> = sorted.iter().map(String::as_str).collect();
    let global_snapshot = cache()
        .read()
        .map(|g| g.global_packs.clone())
        .unwrap_or_default();

    let mut active: Vec<&DlpPack> = Vec::new();
    for pack in builtin_packs() {
        if enabled_set.contains(pack.id.as_str()) {
            active.push(pack);
        }
    }
    for pack in &global_snapshot {
        if enabled_set.contains(pack.id.as_str()) {
            active.push(pack);
        }
    }
    let compiled = Arc::new(compile_packs(&active));
    if let Ok(mut guard) = cache().write() {
        guard.compiled_by_key.insert(key, Arc::clone(&compiled));
    }
    compiled
}

/// Full 3-tier compilation including project `.g-harness/dlp-packs/*.json`.
pub fn compile_for_context(
    config_dir: &Path,
    enabled_ids: &[String],
    project_folders: &[String],
) -> Arc<CompiledDlpProfile> {
    let enabled_set: HashSet<String> = enabled_ids
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let discovered = discover_all_packs(config_dir, project_folders);
    let active: Vec<&DlpPack> = discovered
        .iter()
        .filter(|d| enabled_set.contains(&d.pack.id))
        .map(|d| &d.pack)
        .collect();
    Arc::new(compile_packs(&active))
}

// ---------------------------------------------------------------------------
// Execution: rules, prose augmentation, and NER noise filtering
// ---------------------------------------------------------------------------

const STOP_TRIM_CHARS: &[char] = &['«', '»', '"', '\'', '„', '“', '”', '(', ')', ',', '.', ';', ':'];

fn normalize_stop_phrase(raw: &str) -> String {
    raw.trim()
        .trim_matches(STOP_TRIM_CHARS)
        .to_lowercase()
        .replace('ё', "е")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn stem_stop_word(word: &str) -> String {
    let chars = word.chars().count();
    if chars <= 3 {
        return word.to_string();
    }
    let is_cyr = word.chars().any(|c| ('\u{0400}'..='\u{04FF}').contains(&c));
    if is_cyr {
        for suffix in [
            "ами", "ями", "ах", "ях", "ого", "его", "ому", "ему", "ыми", "ими", "ов", "ев", "ей",
            "ом", "ем", "ой", "ою", "ую", "юю", "ый", "ий", "ая", "яя", "ое", "ее", "ые", "ие",
            "а", "я", "у", "ю", "е", "и", "ы", "ь",
        ] {
            if let Some(stem) = word.strip_suffix(suffix) {
                if stem.chars().count() >= 4 {
                    return stem.to_string();
                }
            }
        }
    } else if let Some(stem) = word.strip_suffix('s') {
        if stem.chars().count() >= 4 {
            return stem.to_string();
        }
    }
    word.to_string()
}

fn stem_stop_phrase(norm: &str) -> String {
    norm.split_whitespace()
        .map(stem_stop_word)
        .collect::<Vec<_>>()
        .join(" ")
}

fn has_legal_org_marker(text: &str, prefixes: &[String]) -> bool {
    let folded = normalize_stop_phrase(text);
    for raw in prefixes {
        let m = normalize_stop_phrase(raw);
        if m.is_empty() {
            continue;
        }
        if folded.starts_with(&m) {
            let next_ch = folded[m.len()..].chars().next();
            if next_ch.is_none_or(|c| !c.is_alphanumeric()) {
                return true;
            }
        }
        if folded.ends_with(&m) {
            let cut = folded.len() - m.len();
            let prev_ch = folded[..cut].chars().next_back();
            if prev_ch.is_none_or(|c| !c.is_alphanumeric()) {
                return true;
            }
        }
    }
    false
}

fn run_rule_list(rules: &[CompiledRule], text: &str) -> Vec<(i32, RuleMatch)> {
    let mut raw_hits: Vec<(i32, RuleMatch)> = Vec::new();
    for rule in rules {
        for caps in rule.regex.captures_iter(text) {
            let Some(m) = caps.get(rule.capture_group) else {
                continue;
            };
            let slice = m.as_str();
            if slice.is_empty() || slice.contains('\n') || slice.contains('\r') {
                continue;
            }
            if !validate_candidate(rule.validator, slice) {
                continue;
            }
            raw_hits.push((
                rule.priority,
                RuleMatch {
                    start: m.start(),
                    end: m.end(),
                    category: rule.category.clone(),
                    rule_id: rule.id.clone(),
                    one_way_mask: rule.one_way_mask.clone(),
                },
            ));
        }
    }
    raw_hits.sort_by(|(pa, a), (pb, b)| {
        pb.cmp(pa)
            .then_with(|| (b.end - b.start).cmp(&(a.end - a.start)))
            .then_with(|| a.start.cmp(&b.start))
    });
    let mut accepted: Vec<(i32, RuleMatch)> = Vec::new();
    for (prio, hit) in raw_hits {
        if accepted
            .iter()
            .all(|(_, taken)| hit.end <= taken.start || hit.start >= taken.end)
        {
            accepted.push((prio, hit));
        }
    }
    accepted.sort_by_key(|(_, h)| h.start);
    accepted
}

impl CompiledDlpProfile {
    pub fn has_prose_rules(&self) -> bool {
        !self.prose_rules.is_empty()
    }

    /// Finds all non-overlapping deterministic rule matches in `text`.
    pub fn find_rule_matches(&self, text: &str) -> Vec<RuleMatch> {
        if self.rules.is_empty() || text.is_empty() {
            return Vec::new();
        }
        run_rule_list(&self.rules, text)
            .into_iter()
            .map(|(_, m)| m)
            .collect()
    }

    /// Finds deterministic prose entity matches (e.g. quoted legal orgs, FIO) outside code fences.
    pub fn find_prose_entities(&self, text: &str) -> Vec<DetectedSpan> {
        if self.prose_rules.is_empty() || text.is_empty() {
            return Vec::new();
        }
        run_rule_list(&self.prose_rules, text)
            .into_iter()
            .map(|(_, m)| DetectedSpan {
                start: m.start,
                end: m.end,
                category: m.category,
                source: "dlp-pack",
            })
            .collect()
    }

    fn is_ner_noise(&self, category: &str, raw: &str) -> bool {
        let norm = normalize_stop_phrase(raw);
        if norm.is_empty() {
            return true;
        }
        if self.stop_words_exact.contains(&norm) {
            return true;
        }
        let stemmed = stem_stop_phrase(&norm);
        if self.stop_words_stemmed.contains(&stemmed) {
            return true;
        }
        let cat = category.trim().to_ascii_uppercase();
        if cat == "ORG" {
            if let Some(first) = norm.split_whitespace().next() {
                if self.stop_prefixes.contains(first)
                    || self.stop_prefixes.contains(&stem_stop_word(first))
                {
                    return true;
                }
            }
        }
        if self.ignore_digits_categories.contains(&cat)
            && norm.chars().any(|c| c.is_ascii_digit())
            && !has_legal_org_marker(raw, &self.clustering.org_legal_prefixes)
        {
            return true;
        }
        false
    }

    /// Unified NER post-processor: expands legal org prefixes, filters noisy
    /// legal roles / public agencies / form codes, and augments with pack prose rules.
    pub fn postprocess_ner_spans(
        &self,
        text: &str,
        ner_spans: Vec<DetectedSpan>,
    ) -> Vec<DetectedSpan> {
        let mut combined: Vec<DetectedSpan> = Vec::with_capacity(ner_spans.len() + 8);
        for mut span in ner_spans {
            if span.start >= span.end
                || span.end > text.len()
                || !text.is_char_boundary(span.start)
                || !text.is_char_boundary(span.end)
            {
                continue;
            }
            if span.category.eq_ignore_ascii_case("ORG") {
                let (ns, ne) = expand_org_legal_prefix(
                    text,
                    span.start,
                    span.end,
                    &self.clustering.org_legal_prefixes,
                );
                span.start = ns;
                span.end = ne;
            }
            let slice = &text[span.start..span.end];
            if !matches!(span.source, "glossary" | "manual" | "dlp-pack")
                && self.is_ner_noise(&span.category, slice)
            {
                continue;
            }
            combined.push(span);
        }

        combined.extend(self.find_prose_entities(text));

        // Resolve overlaps: longest span wins, then deterministic pack rule over NER, then start.
        combined.sort_by(|a, b| {
            (b.end - b.start)
                .cmp(&(a.end - a.start))
                .then_with(|| (b.source == "dlp-pack").cmp(&(a.source == "dlp-pack")))
                .then_with(|| a.start.cmp(&b.start))
        });
        let mut accepted: Vec<DetectedSpan> = Vec::new();
        for span in combined {
            if accepted
                .iter()
                .all(|taken| span.end <= taken.start || span.start >= taken.end)
            {
                accepted.push(span);
            }
        }
        accepted.sort_by_key(|s| s.start);
        accepted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span_of(text: &str, needle: &str, category: &str) -> DetectedSpan {
        let start = text.find(needle).expect("needle in test text");
        DetectedSpan {
            start,
            end: start + needle.len(),
            category: category.to_string(),
            source: "ner",
        }
    }

    #[test]
    fn default_universal_pack_masks_iban_and_cards_without_regional_false_positives() {
        let profile = compile_for_enabled_ids(&["universal-financial".into()]);
        let text = concat!(
            "Pay DE89 3704 0044 0532 0130 00 or card 4276 3800 1234 5679. ",
            "Barcode 5012345678900, ts 1712345678, ms 1700000000000, order 8120400123."
        );
        let hits = profile.find_rule_matches(text);
        let found: Vec<(&str, &str)> = hits
            .iter()
            .map(|h| (h.category.as_str(), &text[h.start..h.end]))
            .collect();
        assert!(
            found.contains(&("IBAN", "DE89 3704 0044 0532 0130 00")),
            "{found:?}"
        );
        assert!(
            found.contains(&("CARD", "4276 3800 1234 5679")),
            "{found:?}"
        );
        assert_eq!(
            found.len(),
            2,
            "must not false-positive on barcodes or timestamps: {found:?}"
        );
    }

    #[test]
    fn ru_pack_detects_compound_inn_kpp_and_never_crosses_newlines() {
        let profile = compile_for_enabled_ids(&["universal-financial".into(), "ru-152fz".into()]);
        let text = concat!(
            "ИНН/КПП 7707083893/773601001, БИК 044525225, ",
            "СНИЛС 112-233-445 95, ОГРН 1027700132195, ",
            "р/с 40702810900000012345, паспорт 45 12 654321, ts=1712345678"
        );
        let hits = profile.find_rule_matches(text);
        let found: Vec<(&str, &str)> = hits
            .iter()
            .map(|h| (h.category.as_str(), &text[h.start..h.end]))
            .collect();
        assert!(found.contains(&("INN", "7707083893")), "{found:?}");
        assert!(found.contains(&("KPP", "773601001")), "{found:?}");
        assert!(found.contains(&("BIK", "044525225")), "{found:?}");
        assert!(found.contains(&("SNILS", "112-233-445 95")), "{found:?}");
        assert!(found.contains(&("OGRN", "1027700132195")), "{found:?}");
        assert!(
            found.contains(&("ACCOUNT", "40702810900000012345")),
            "{found:?}"
        );
        assert!(found.contains(&("PASSPORT", "45 12 654321")), "{found:?}");
        assert!(!found.iter().any(|(_, v)| v.contains("1712345678")));

        let multiline = "ИНН\n7707083893\nКПП\n773601001";
        assert!(profile.find_rule_matches(multiline).is_empty());
    }

    #[test]
    fn us_and_eu_packs_validate_regional_identifiers() {
        let us = compile_for_enabled_ids(&["us-pii".into()]);
        let us_text = "SSN 123-45-6789 invalid 666-45-6789 EIN 12-3456789";
        let us_hits: Vec<(&str, &str)> = us
            .find_rule_matches(us_text)
            .into_iter()
            .map(|h| {
                (
                    if h.category == "SSN" { "SSN" } else { "EIN" },
                    &us_text[h.start..h.end],
                )
            })
            .collect();
        assert_eq!(us_hits, vec![("SSN", "123-45-6789"), ("EIN", "12-3456789")]);

        let eu = compile_for_enabled_ids(&["eu-gdpr".into()]);
        let eu_text = "USt-IdNr: DE123456789";
        let eu_hits = eu.find_rule_matches(eu_text);
        assert_eq!(eu_hits.len(), 1);
        assert_eq!(eu_hits[0].category, "VAT_ID");
        assert_eq!(&eu_text[eu_hits[0].start..eu_hits[0].end], "DE123456789");
    }

    #[test]
    fn rejects_unsafe_or_malformed_custom_packs() {
        // Multiline dot-all (?s) rejected
        let multiline_pack = r#"{
            "schemaVersion": 1,
            "id": "bad-ml",
            "name": "Bad",
            "rules": [{"id": "r1", "category": "X", "pattern": "(?s)foo.*bar"}]
        }"#;
        assert!(parse_and_validate_pack(multiline_pack).is_err());

        // Capture group out of bounds rejected
        let bad_group = r#"{
            "schemaVersion": 1,
            "id": "bad-grp",
            "name": "Bad",
            "rules": [{"id": "r1", "category": "X", "pattern": "DOG-\\d{4}", "captureGroup": 2}]
        }"#;
        assert!(parse_and_validate_pack(bad_group).is_err());

        // Invalid regex rejected
        let bad_regex = r#"{
            "schemaVersion": 1,
            "id": "bad-re",
            "name": "Bad",
            "rules": [{"id": "r1", "category": "X", "pattern": "[unclosed"}]
        }"#;
        assert!(parse_and_validate_pack(bad_regex).is_err());
    }

    #[test]
    fn custom_corporate_pack_saves_loads_and_matches_in_3_tier_discovery() {
        let tmp = std::env::temp_dir().join(format!("g-harness-packs-{}", uuid::Uuid::new_v4()));
        let cfg = tmp.join("cfg");
        let proj = tmp.join("proj");
        std::fs::create_dir_all(&cfg).unwrap();
        std::fs::create_dir_all(&proj).unwrap();

        let corp_pack = r#"{
            "schemaVersion": 1,
            "id": "acme-contracts",
            "name": "Acme Corp Contracts",
            "description": "Internal contract codes",
            "region": "custom",
            "rules": [{
                "id": "acme-contract-id",
                "category": "CONTRACT_ID",
                "pattern": "(?:^|[^A-Za-z0-9\\r\\n])(DOG-202\\d-\\d{4})(?:$|[^A-Za-z0-9\\r\\n])",
                "captureGroup": 1,
                "priority": 70,
                "oneWayMask": "DOG-••••-••••"
            }],
            "terms": [{"term": "Project Phoenix", "category": "CODENAME"}]
        }"#;

        let saved = save_custom_pack(&cfg, Some(&proj), corp_pack).expect("save project pack");
        assert_eq!(saved.id, "acme-contracts");
        assert_eq!(saved.scope, "project");
        assert!(saved.editable);

        let folders = vec![proj.display().to_string()];
        let enabled = vec!["universal-financial".into(), "acme-contracts".into()];
        let listed = list_packs(&cfg, &folders, &enabled);
        assert!(listed.iter().any(|p| p.id == "acme-contracts" && p.enabled));

        let profile = compile_for_context(&cfg, &enabled, &folders);
        let text = "Sign DOG-2026-0412 for Project Phoenix";
        let hits = profile.find_rule_matches(text);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].category, "CONTRACT_ID");
        assert_eq!(&text[hits[0].start..hits[0].end], "DOG-2026-0412");
        assert_eq!(
            profile.terms,
            vec![("Project Phoenix".to_string(), "CODENAME".to_string())]
        );

        delete_custom_pack(&cfg, Some(&proj), "acme-contracts").expect("delete project pack");
        let after = list_packs(&cfg, &folders, &enabled);
        assert!(!after.iter().any(|p| p.id == "acme-contracts"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn postprocess_filters_en_and_ru_roles_while_preserving_legal_orgs_and_ip() {
        let profile = compile_for_enabled_ids(&["universal-financial".into(), "ru-152fz".into()]);
        let text = "Supplier и Поставщика уведомил Заказчику через ФНС по КС-3. Договор с ООО «Строй-2025», Acme 2025 LLC и ИП Соколов А.В.";
        let ner = vec![
            span_of(text, "Supplier", "ORG"),
            span_of(text, "Поставщика", "ORG"),
            span_of(text, "Заказчику", "ORG"),
            span_of(text, "ФНС", "ORG"),
            span_of(text, "КС-3", "ORG"),
            span_of(text, "Строй-2025", "ORG"),
            span_of(text, "Acme 2025 LLC", "ORG"),
        ];
        let kept = profile.postprocess_ner_spans(text, ner);
        let out: Vec<(&str, &str)> = kept
            .iter()
            .map(|s| (s.category.as_str(), &text[s.start..s.end]))
            .collect();
        assert_eq!(
            out,
            vec![
                ("ORG", "ООО «Строй-2025»"),
                ("ORG", "Acme 2025 LLC"),
                ("PERSON", "Соколов А.В."),
            ]
        );
    }
}

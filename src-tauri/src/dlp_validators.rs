//! Pure-Rust mathematical validators and script-aware entity clustering
//! primitives for declarative DLP packs.
//!
//! All validators implement public official standards (ISO/IEC 7812 Luhn,
//! ISO 13616 IBAN mod-97, FNS INN/OGRN/KPP, PFR SNILS, SSA SSN, GB 11643 CN ID)
//! with zero external dependencies beyond `serde`.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

/// Mathematical or structural validator attached to a declarative DLP rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValidatorKind {
    #[default]
    None,
    Luhn,
    CardBinLuhn,
    Iban,
    RuInn,
    RuSnils,
    RuOgrn,
    RuKppRegion,
    UsSsn,
    CnId18,
}

/// Script-aware person clustering strategies enabled by active DLP packs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PersonMatcherKind {
    Latin,
    CyrillicFio,
}

/// Phone normalization strategy for `SessionVault` key clustering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhoneNormalizerKind {
    #[default]
    DigitsOnly,
    #[serde(rename = "ru_8_to_7")]
    Ru8To7,
}

/// Merged clustering configuration compiled from active DLP packs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClusteringRules {
    pub digits_only_categories: HashSet<String>,
    pub org_legal_prefixes: Vec<String>,
    pub phone_normalizer: PhoneNormalizerKind,
    pub person_matchers: Vec<PersonMatcherKind>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PersonGender {
    Masc,
    Femn,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonSignature {
    pub script: PersonMatcherKind,
    pub surname_stem: Option<String>,
    pub name_stem: Option<String>,
    pub name_initial: Option<char>,
    pub patr_stem: Option<String>,
    pub patr_initial: Option<char>,
    pub gender: Option<PersonGender>,
}

// ---------------------------------------------------------------------------
// Mathematical & structural validators
// ---------------------------------------------------------------------------

fn ascii_digits(s: &str) -> Vec<u8> {
    s.bytes()
        .filter(u8::is_ascii_digit)
        .map(|b| b - b'0')
        .collect()
}

/// Evaluates `kind` against a captured candidate string.
pub fn validate_candidate(kind: ValidatorKind, candidate: &str) -> bool {
    match kind {
        ValidatorKind::None => true,
        ValidatorKind::Luhn => is_valid_luhn(candidate),
        ValidatorKind::CardBinLuhn => is_valid_card_bin_luhn(candidate),
        ValidatorKind::Iban => is_valid_iban(candidate),
        ValidatorKind::RuInn => is_valid_ru_inn(candidate),
        ValidatorKind::RuSnils => is_valid_ru_snils(candidate),
        ValidatorKind::RuOgrn => is_valid_ru_ogrn(candidate),
        ValidatorKind::RuKppRegion => is_valid_ru_kpp_region(candidate),
        ValidatorKind::UsSsn => is_valid_us_ssn(candidate),
        ValidatorKind::CnId18 => is_valid_cn_id18(candidate),
    }
}

pub fn is_valid_luhn(raw: &str) -> bool {
    let d = ascii_digits(raw);
    if !(15..=19).contains(&d.len()) {
        return false;
    }
    let mut sum: u32 = 0;
    for (i, &digit) in d.iter().rev().enumerate() {
        let mut x = u32::from(digit);
        if i % 2 == 1 {
            x *= 2;
            if x > 9 {
                x -= 9;
            }
        }
        sum += x;
    }
    sum.is_multiple_of(10)
}

pub fn is_valid_card_bin_luhn(raw: &str) -> bool {
    let d = ascii_digits(raw);
    if !is_valid_luhn(raw) {
        return false;
    }
    let len = d.len();
    let p2 = u16::from(d[0]) * 10 + u16::from(d[1]);
    let p4 = p2 * 100 + u16::from(d[2]) * 10 + u16::from(d[3]);
    // Amex: 15 digits (34, 37)
    if (p2 == 34 || p2 == 37) && len == 15 {
        return true;
    }
    if !(16..=19).contains(&len) {
        return false;
    }
    // Visa (4), Mastercard (51..=55, 2221..=2720), Mir (2200..=2204), UnionPay (62), Discover (6011, 65, 644..=649)
    let p3 = p2 * 10 + u16::from(d[2]);
    d[0] == 4
        || (51..=55).contains(&p2)
        || (2221..=2720).contains(&p4)
        || (2200..=2204).contains(&p4)
        || p2 == 62
        || p4 == 6011
        || p2 == 65
        || (644..=649).contains(&p3)
}

pub fn is_valid_iban(raw: &str) -> bool {
    let compact: String = raw
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let bytes = compact.as_bytes();
    if !(15..=34).contains(&bytes.len()) {
        return false;
    }
    if !bytes[0].is_ascii_uppercase()
        || !bytes[1].is_ascii_uppercase()
        || !bytes[2].is_ascii_digit()
        || !bytes[3].is_ascii_digit()
        || !bytes[4..].iter().all(u8::is_ascii_alphanumeric)
    {
        return false;
    }
    // ISO 13616 mod-97 check: rearrange first 4 chars to end, letters A=10..Z=35.
    let mut rem: u32 = 0;
    for &b in bytes[4..].iter().chain(bytes[..4].iter()) {
        if b.is_ascii_digit() {
            rem = (rem * 10 + u32::from(b - b'0')) % 97;
        } else {
            let val = u32::from(b - b'A') + 10;
            rem = (rem * 100 + val) % 97;
        }
    }
    rem == 1
}

pub fn is_valid_ru_inn(raw: &str) -> bool {
    let d = ascii_digits(raw);
    if d.len() != 10 && d.len() != 12 {
        return false;
    }
    if d[0] == 0 && d[1] == 0 {
        return false;
    }
    if d.len() == 10 {
        const W: [u32; 9] = [2, 4, 10, 3, 5, 9, 4, 6, 8];
        let sum: u32 = W.iter().zip(&d[..9]).map(|(&w, &x)| w * u32::from(x)).sum();
        (sum % 11) % 10 == u32::from(d[9])
    } else {
        const W11: [u32; 10] = [7, 2, 4, 10, 3, 5, 9, 4, 6, 8];
        const W12: [u32; 11] = [3, 7, 2, 4, 10, 3, 5, 9, 4, 6, 8];
        let c11: u32 = W11
            .iter()
            .zip(&d[..10])
            .map(|(&w, &x)| w * u32::from(x))
            .sum::<u32>()
            % 11
            % 10;
        let c12: u32 = W12
            .iter()
            .zip(&d[..11])
            .map(|(&w, &x)| w * u32::from(x))
            .sum::<u32>()
            % 11
            % 10;
        c11 == u32::from(d[10]) && c12 == u32::from(d[11])
    }
}

pub fn is_valid_ru_snils(raw: &str) -> bool {
    let d = ascii_digits(raw);
    if d.len() != 11 {
        return false;
    }
    let sum: u32 = (0..9).map(|i| u32::from(d[i]) * (9 - i as u32)).sum();
    let check = if sum < 100 {
        sum
    } else if sum == 100 || sum == 101 {
        0
    } else {
        let r = sum % 101;
        if r == 100 {
            0
        } else {
            r
        }
    };
    check == u32::from(d[9]) * 10 + u32::from(d[10])
}

pub fn is_valid_ru_ogrn(raw: &str) -> bool {
    let d = ascii_digits(raw);
    if d.len() == 13 {
        let lead = d[0];
        let year = d[1] * 10 + d[2];
        let region = d[3] * 10 + d[4];
        if (lead != 1 && lead != 5) || !(2..=39).contains(&year) || !(1..=99).contains(&region) {
            return false;
        }
        let mut prefix: u64 = 0;
        for &x in &d[..12] {
            prefix = prefix * 10 + u64::from(x);
        }
        (prefix % 11) % 10 == u64::from(d[12])
    } else if d.len() == 15 {
        let lead = d[0];
        let year = d[1] * 10 + d[2];
        let region = d[3] * 10 + d[4];
        if (lead != 3 && lead != 4) || !(4..=39).contains(&year) || !(1..=99).contains(&region) {
            return false;
        }
        let mut prefix: u64 = 0;
        for &x in &d[..14] {
            prefix = prefix * 10 + u64::from(x);
        }
        (prefix % 13) % 10 == u64::from(d[14])
    } else {
        false
    }
}

pub fn is_valid_ru_kpp_region(raw: &str) -> bool {
    let compact: String = raw
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let b = compact.as_bytes();
    if b.len() != 9 {
        return false;
    }
    if !b[0..4].iter().all(u8::is_ascii_digit)
        || !b[4..6]
            .iter()
            .all(|c| c.is_ascii_digit() || c.is_ascii_uppercase())
        || !b[6..9].iter().all(u8::is_ascii_digit)
    {
        return false;
    }
    let region = (b[0] - b'0') * 10 + (b[1] - b'0');
    (1..=99).contains(&region)
}

pub fn is_valid_us_ssn(raw: &str) -> bool {
    let d = ascii_digits(raw);
    if d.len() != 9 {
        return false;
    }
    let area = u16::from(d[0]) * 100 + u16::from(d[1]) * 10 + u16::from(d[2]);
    let group = u16::from(d[3]) * 10 + u16::from(d[4]);
    let serial =
        u16::from(d[5]) * 1000 + u16::from(d[6]) * 100 + u16::from(d[7]) * 10 + u16::from(d[8]);
    area != 0 && area != 666 && area < 900 && group != 0 && serial != 0
}

pub fn is_valid_cn_id18(raw: &str) -> bool {
    let compact: String = raw
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let b = compact.as_bytes();
    if b.len() != 18 || !b[..17].iter().all(u8::is_ascii_digit) {
        return false;
    }
    const WEIGHTS: [u32; 17] = [7, 9, 10, 5, 8, 4, 2, 1, 6, 3, 7, 9, 10, 5, 8, 4, 2];
    const CHECK: &[u8; 11] = b"10X98765432";
    let sum: u32 = WEIGHTS
        .iter()
        .zip(&b[..17])
        .map(|(&w, &ch)| w * u32::from(ch - b'0'))
        .sum();
    CHECK[(sum % 11) as usize] == b[17]
}

// ---------------------------------------------------------------------------
// Canonical key normalization & ORG legal prefix expansion
// ---------------------------------------------------------------------------

const QUOTE_CHARS: &[char] = &['«', '»', '"', '\'', '„', '“', '”', '‘', '’'];

fn fold_plain(s: &str) -> String {
    s.to_lowercase().replace('ё', "е")
}

fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn strip_org_legal_tokens(raw: &str, prefixes: &[String]) -> String {
    let mut cleaned = collapse_ws(raw.trim().trim_matches(QUOTE_CHARS));
    if prefixes.is_empty() || cleaned.is_empty() {
        return fold_plain(&cleaned);
    }
    // Prepare sorted longest-first folded legal markers.
    let mut markers: Vec<String> = prefixes
        .iter()
        .map(|p| fold_plain(p.trim()))
        .filter(|p| !p.is_empty())
        .collect();
    markers.sort_by_key(|m| std::cmp::Reverse(m.len()));

    // Strip leading or trailing legal form marker (e.g. "ООО «Ромашка»", "Acme GmbH", "Northstar LLC").
    for _ in 0..2 {
        let folded = fold_plain(&cleaned);
        let mut changed = false;
        for marker in &markers {
            if let Some(rest) = strip_marker_prefix(&cleaned, &folded, marker) {
                cleaned = rest.trim().trim_matches(QUOTE_CHARS).trim().to_string();
                changed = true;
                break;
            }
            if let Some(rest) = strip_marker_suffix(&cleaned, &folded, marker) {
                cleaned = rest
                    .trim()
                    .trim_end_matches([',', '.'])
                    .trim_matches(QUOTE_CHARS)
                    .trim()
                    .to_string();
                changed = true;
                break;
            }
        }
        if !changed {
            break;
        }
    }
    fold_plain(&collapse_ws(cleaned.trim().trim_matches(QUOTE_CHARS)))
}

fn strip_marker_prefix<'a>(orig: &'a str, folded: &str, marker: &str) -> Option<&'a str> {
    if !folded.starts_with(marker) {
        return None;
    }
    let marker_chars = marker.chars().count();
    let split_byte = orig
        .char_indices()
        .nth(marker_chars)
        .map(|(i, _)| i)
        .unwrap_or(orig.len());
    let rest = &orig[split_byte..];
    let next = rest.chars().next()?;
    if next.is_whitespace() || QUOTE_CHARS.contains(&next) || next == '.' {
        let rest = rest.trim_start_matches('.').trim_start();
        if !rest.is_empty() {
            return Some(rest);
        }
    }
    None
}

fn strip_marker_suffix<'a>(orig: &'a str, folded: &str, marker: &str) -> Option<&'a str> {
    let trimmed_folded = folded.trim_end_matches('.');
    if !trimmed_folded.ends_with(marker) {
        return None;
    }
    let total_chars = trimmed_folded.chars().count();
    let marker_chars = marker.chars().count();
    if total_chars <= marker_chars {
        return None;
    }
    let prefix_chars = total_chars - marker_chars;
    let split_byte = orig
        .char_indices()
        .nth(prefix_chars)
        .map(|(i, _)| i)
        .unwrap_or(0);
    let head = &orig[..split_byte];
    let prev = head.chars().next_back()?;
    if prev.is_whitespace() || prev == ',' || QUOTE_CHARS.contains(&prev) {
        let head = head.trim_end();
        if !head.is_empty() {
            return Some(head);
        }
    }
    None
}

/// Computes the canonical grouping key for `SessionVault` deduplication.
pub fn canonical_vault_key(category: &str, raw: &str, rules: &ClusteringRules) -> String {
    let cat = category.trim().to_ascii_uppercase();
    if cat == "EMAIL" {
        return format!("EMAIL:{}", raw.trim().to_ascii_lowercase());
    }
    if cat == "PHONE" {
        let mut digits: String = raw.chars().filter(char::is_ascii_digit).collect();
        if rules.phone_normalizer == PhoneNormalizerKind::Ru8To7
            && digits.len() == 11
            && digits.starts_with('8')
        {
            digits.replace_range(0..1, "7");
        }
        return format!("PHONE:{digits}");
    }
    if rules.digits_only_categories.contains(&cat) {
        let norm: String = if cat == "IBAN" || cat == "KPP" {
            raw.chars()
                .filter(char::is_ascii_alphanumeric)
                .map(|c| c.to_ascii_uppercase())
                .collect()
        } else {
            raw.chars().filter(char::is_ascii_digit).collect()
        };
        if !norm.is_empty() {
            return format!("{cat}:{norm}");
        }
    }
    if cat == "ORG" {
        let norm = strip_org_legal_tokens(raw, &rules.org_legal_prefixes);
        if !norm.is_empty() {
            return format!("ORG:{norm}");
        }
    }
    format!("{cat}:{}", collapse_ws(raw.trim()))
}

fn is_horizontal_ws(ch: char) -> bool {
    ch.is_whitespace() && ch != '\n' && ch != '\r'
}

fn matching_close_quote(open: char) -> Option<char> {
    match open {
        '«' => Some('»'),
        '"' => Some('"'),
        '„' => Some('“'),
        '“' => Some('”'),
        '\'' => Some('\''),
        _ => None,
    }
}

/// Expands an `ORG` span left (and matching closing quote right) on the same
/// line when immediately preceded by a configured corporate legal prefix.
pub fn expand_org_legal_prefix(
    text: &str,
    start: usize,
    end: usize,
    prefixes: &[String],
) -> (usize, usize) {
    if prefixes.is_empty() || start == 0 || start > end || end > text.len() {
        return (start, end);
    }
    if !text.is_char_boundary(start) || !text.is_char_boundary(end) {
        return (start, end);
    }
    let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
    let before = &text[line_start..start];

    // Step past optional opening quote immediately before `start`.
    let trimmed_right = before.trim_end_matches(is_horizontal_ws);
    let (after_quote, opened_quote) = match trimmed_right.chars().next_back() {
        Some(q) if matching_close_quote(q).is_some() => (
            &trimmed_right[..trimmed_right.len() - q.len_utf8()],
            Some(q),
        ),
        _ => (trimmed_right, None),
    };

    // There must be whitespace or an opening quote between legal prefix and org name.
    let had_sep = opened_quote.is_some() || trimmed_right.len() < before.len();
    if !had_sep {
        return (start, end);
    }

    let prefix_region = after_quote.trim_end_matches(is_horizontal_ws);
    let folded_region = fold_plain(prefix_region);
    let mut best_start: Option<usize> = None;

    for raw_prefix in prefixes {
        let marker = fold_plain(raw_prefix.trim());
        if marker.is_empty() || !folded_region.ends_with(&marker) {
            continue;
        }
        let marker_chars = marker.chars().count();
        let region_chars = prefix_region.chars().count();
        if region_chars < marker_chars {
            continue;
        }
        let start_char_idx = region_chars - marker_chars;
        let rel_byte = prefix_region
            .char_indices()
            .nth(start_char_idx)
            .map(|(i, _)| i)
            .unwrap_or(0);
        // Must have a non-alphanumeric boundary before the prefix.
        if rel_byte > 0 {
            if let Some(prev) = prefix_region[..rel_byte].chars().next_back() {
                if prev.is_alphanumeric() {
                    continue;
                }
            }
        }
        let abs_start = line_start + rel_byte;
        best_start = Some(match best_start {
            Some(cur) => cur.min(abs_start),
            None => abs_start,
        });
    }

    let Some(new_start) = best_start else {
        return (start, end);
    };

    let mut new_end = end;
    if let Some(open_q) = opened_quote {
        if let Some(close_q) = matching_close_quote(open_q) {
            if text[end..].starts_with(close_q) {
                new_end += close_q.len_utf8();
            }
        }
    }
    (new_start, new_end)
}

// ---------------------------------------------------------------------------
// Script-aware person clustering (Cyrillic FIO + Latin names)
// ---------------------------------------------------------------------------

fn has_cyrillic(s: &str) -> bool {
    s.chars().any(|c| ('\u{0400}'..='\u{04FF}').contains(&c))
}

fn has_latin(s: &str) -> bool {
    s.chars().any(|c| c.is_ascii_alphabetic())
}

fn tokenize_person_words(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    for piece in raw.split_whitespace() {
        let cleaned = piece.trim_matches(|c: char| matches!(c, ',' | ';' | ':' | '«' | '»' | '"'));
        if cleaned.is_empty() {
            continue;
        }
        // Split glued initials like "А.Г." or "J.R." into ["А.", "Г."].
        if cleaned.contains('.') && cleaned.ends_with('.') && cleaned.matches('.').count() >= 2 {
            for part in cleaned.split('.').filter(|p| !p.is_empty()) {
                out.push(format!("{part}."));
            }
        } else {
            out.push(cleaned.to_string());
        }
    }
    out
}

fn is_initial_token(w: &str) -> bool {
    let stripped = w.trim_end_matches('.');
    w.ends_with('.') && stripped.chars().count() == 1 && stripped.chars().all(char::is_alphabetic)
}

fn initial_char(w: &str) -> Option<char> {
    fold_plain(w).chars().find(|c| c.is_alphabetic())
}

fn is_cyrillic_patronymic(word: &str) -> bool {
    let low = fold_plain(word);
    if low.chars().count() <= 5 {
        return false;
    }
    const PATR_SUFFIXES: &[&str] = &[
        "вич",
        "вича",
        "вичу",
        "вичем",
        "виче",
        "ич",
        "ича",
        "ичу",
        "ичем",
        "иче",
        "вна",
        "вны",
        "вне",
        "вну",
        "вной",
        "вною",
        "чна",
        "чны",
        "чне",
        "чну",
        "чной",
        "чною",
        "ична",
        "ичны",
        "ичне",
        "ичну",
        "ичной",
        "ичною",
    ];
    PATR_SUFFIXES.iter().any(|s| low.ends_with(s))
}

fn normalize_cyrillic_patronymic(word: &str) -> (String, Option<PersonGender>) {
    let low = fold_plain(word);
    // Feminine patronymic: -вна/-чна + case endings
    for (oblique, nom) in [
        ("вною", "вна"),
        ("вной", "вна"),
        ("вны", "вна"),
        ("вне", "вна"),
        ("вну", "вна"),
        ("вна", "вна"),
        ("чною", "чна"),
        ("чной", "чна"),
        ("чны", "чна"),
        ("чне", "чна"),
        ("чну", "чна"),
        ("чна", "чна"),
    ] {
        if low.ends_with(oblique) {
            let cut = word.len() - oblique.len();
            if word.is_char_boundary(cut) {
                return (format!("{}{}", &word[..cut], nom), Some(PersonGender::Femn));
            }
        }
    }
    // Masculine patronymic: -вич/-ич + case endings
    for (oblique, nom) in [
        ("вичем", "вич"),
        ("вича", "вич"),
        ("вичу", "вич"),
        ("виче", "вич"),
        ("вич", "вич"),
        ("ичем", "ич"),
        ("ича", "ич"),
        ("ичу", "ич"),
        ("иче", "ич"),
        ("ич", "ич"),
    ] {
        if low.ends_with(oblique) {
            let cut = word.len() - oblique.len();
            if word.is_char_boundary(cut) {
                return (format!("{}{}", &word[..cut], nom), Some(PersonGender::Masc));
            }
        }
    }
    (word.to_string(), None)
}

fn looks_like_cyrillic_surname(word: &str) -> bool {
    let low = fold_plain(word);
    const MARKERS: &[&str] = &[
        "ов",
        "ова",
        "ову",
        "овым",
        "овом",
        "ове",
        "овой",
        "овую",
        "ев",
        "ева",
        "еву",
        "евым",
        "евом",
        "еве",
        "евой",
        "евую",
        "ин",
        "ина",
        "ину",
        "иным",
        "ином",
        "ине",
        "иной",
        "иную",
        "ын",
        "ына",
        "ский",
        "ского",
        "скому",
        "ским",
        "ском",
        "ская",
        "ской",
        "скую",
        "цкий",
        "цкого",
        "цкому",
        "цким",
        "цком",
        "цкая",
        "цкой",
        "цкую",
        "ко",
        "ых",
        "их",
    ];
    low.chars().count() >= 4 && MARKERS.iter().any(|m| low.ends_with(m))
}

fn infer_surname_gender(word: &str) -> Option<PersonGender> {
    let low = fold_plain(word);
    if low.ends_with("ская")
        || low.ends_with("цкая")
        || low.ends_with("скую")
        || low.ends_with("цкую")
        || low.ends_with("овой")
        || low.ends_with("евой")
        || low.ends_with("иной")
        || low.ends_with("овую")
        || low.ends_with("евую")
        || low.ends_with("иную")
    {
        return Some(PersonGender::Femn);
    }
    // Nominative feminine -ова/-ева/-ина (only when unambiguous; note masc genitive can also end in -ова!)
    if low.ends_with("ский")
        || low.ends_with("цкий")
        || low.ends_with("ского")
        || low.ends_with("цкого")
        || low.ends_with("овым")
        || low.ends_with("евым")
        || low.ends_with("иным")
        || low.ends_with("ов")
        || low.ends_with("ев")
        || low.ends_with("ин")
        || low.ends_with("ын")
    {
        return Some(PersonGender::Masc);
    }
    None
}

fn normalize_cyrillic_surname(word: &str, gender: Option<PersonGender>) -> String {
    if word.contains('-') {
        return word
            .split('-')
            .map(|p| normalize_cyrillic_surname(p, gender))
            .collect::<Vec<_>>()
            .join("-");
    }
    let low = fold_plain(word);
    // -ский / -цкий / -ская / -цкая
    for suffix in [
        "ского",
        "скому",
        "ским",
        "ском",
        "ской",
        "скую",
        "ская",
        "ский",
    ] {
        if low.ends_with(suffix) && low.len() > suffix.len() {
            let stem_len = word.len() - suffix.len();
            if word.is_char_boundary(stem_len) {
                let end = match gender {
                    Some(PersonGender::Femn) => "ская",
                    Some(PersonGender::Masc) => "ский",
                    None => {
                        if matches!(suffix, "ская" | "ской" | "скую") {
                            "ская"
                        } else {
                            "ский"
                        }
                    }
                };
                return format!("{}{end}", &word[..stem_len]);
            }
        }
    }
    for suffix in [
        "цкого",
        "цкому",
        "цким",
        "цком",
        "цкой",
        "цкую",
        "цкая",
        "цкий",
    ] {
        if low.ends_with(suffix) && low.len() > suffix.len() {
            let stem_len = word.len() - suffix.len();
            if word.is_char_boundary(stem_len) {
                let end = match gender {
                    Some(PersonGender::Femn) => "цкая",
                    Some(PersonGender::Masc) => "цкий",
                    None => {
                        if matches!(suffix, "цкая" | "цкой" | "цкую") {
                            "цкая"
                        } else {
                            "цкий"
                        }
                    }
                };
                return format!("{}{end}", &word[..stem_len]);
            }
        }
    }
    // -ов / -ев / -ин / -ын + oblique endings
    for base in ["ов", "ев", "ин", "ын"] {
        for ending in ["ою", "ой", "ую", "ым", "ом", "а", "у", "е", ""] {
            let full = format!("{base}{ending}");
            if low.ends_with(&full) && low.len() > full.len() {
                let stem_len = word.len() - ending.len();
                if word.is_char_boundary(stem_len) {
                    let base_word = &word[..stem_len];
                    return match gender {
                        Some(PersonGender::Femn) => format!("{base_word}а"),
                        Some(PersonGender::Masc) => base_word.to_string(),
                        None => {
                            if ending.is_empty() || ending == "а" {
                                word.to_string()
                            } else {
                                base_word.to_string()
                            }
                        }
                    };
                }
            }
        }
    }
    word.to_string()
}

fn cyrillic_surname_stem(word: &str, gender: Option<PersonGender>) -> String {
    let nom = fold_plain(&normalize_cyrillic_surname(word, gender));
    // Collapse masc/femn suffix on standard Russian surnames only when matching gender
    // is checked separately: keep gender-neutral stem for -ов/-ова, -ский/-ская.
    if let Some(stem) = nom
        .strip_suffix("ская")
        .or_else(|| nom.strip_suffix("ский"))
    {
        return format!("{stem}ск");
    }
    if let Some(stem) = nom
        .strip_suffix("цкая")
        .or_else(|| nom.strip_suffix("цкий"))
    {
        return format!("{stem}цк");
    }
    for base in ["ов", "ев", "ин", "ын"] {
        let fem = format!("{base}а");
        if let Some(stem) = nom.strip_suffix(&fem) {
            return format!("{stem}{base}");
        }
    }
    // Indeclinable endings stay verbatim.
    if nom.ends_with("ко")
        || nom.ends_with("их")
        || nom.ends_with("ых")
        || nom.ends_with(['о', 'е', 'и', 'у', 'ю'])
    {
        return nom;
    }
    for end in [
        "ого", "его", "ому", "ему", "ом", "ем", "ой", "ей", "а", "я", "у", "ю", "е", "и",
    ] {
        if let Some(stem) = nom.strip_suffix(end) {
            if stem.chars().count() >= 3 {
                return stem.to_string();
            }
        }
    }
    nom
}

fn normalize_cyrillic_given_name(word: &str, gender: Option<PersonGender>) -> String {
    let low = fold_plain(word);
    match gender {
        Some(PersonGender::Masc) => {
            // -ий names: Аркадия / Аркадию / Аркадием / Аркадии -> Аркадий
            for ob in ["ием", "ия", "ию", "ии"] {
                if low.ends_with(ob) && low.chars().count() > 4 {
                    let cut = word.len() - ob.len();
                    if word.is_char_boundary(cut) {
                        return format!("{}ий", &word[..cut]);
                    }
                }
            }
            // -ей names: Сергея / Сергею / Сергеем / Сергее -> Сергей
            for ob in ["еем", "ея", "ею", "ее"] {
                if low.ends_with(ob) && low.chars().count() > 4 {
                    let cut = word.len() - ob.len();
                    if word.is_char_boundary(cut) {
                        return format!("{}ей", &word[..cut]);
                    }
                }
            }
            // Fleeting-vowel masculine names: Павла -> Павел, Петра -> Пётр
            for (ob_stem, nom_name) in [("павл", "Павел"), ("льв", "Лев")] {
                if low.starts_with(ob_stem) && low != fold_plain(nom_name) {
                    return nom_name.to_string();
                }
            }
            // -ь masculine names: Игоря / Игорю / Игорем / Игоре -> Игорь
            for ob in ["ем", "я", "ю"] {
                if low.ends_with(ob) && low.chars().count() > 4 {
                    let cut = word.len() - ob.len();
                    if word.is_char_boundary(cut) {
                        return format!("{}ь", &word[..cut]);
                    }
                }
            }
            // Hard-stem masculine names: Ивана / Ивану / Иваном / Иване -> Иван
            for ob in ["ом", "а", "у", "е"] {
                if low.ends_with(ob) && low.chars().count() > 3 {
                    let cut = word.len() - ob.len();
                    if word.is_char_boundary(cut) {
                        return word[..cut].to_string();
                    }
                }
            }
        }
        Some(PersonGender::Femn) => {
            // -ия names: Марии / Марию / Марией -> Мария
            for ob in ["ией", "иею", "ии", "ию"] {
                if low.ends_with(ob) && low.chars().count() > 4 {
                    let cut = word.len() - ob.len();
                    if word.is_char_boundary(cut) {
                        return format!("{}ия", &word[..cut]);
                    }
                }
            }
            // -а names: Анны / Анне / Анну / Анной -> Анна; Ольги -> Ольга
            for ob in ["ою", "ой", "ы", "и", "е", "у"] {
                if low.ends_with(ob) && low.chars().count() > 3 {
                    let cut = word.len() - ob.len();
                    if word.is_char_boundary(cut) {
                        return format!("{}а", &word[..cut]);
                    }
                }
            }
        }
        None => {}
    }
    word.to_string()
}

fn cyrillic_name_stem(word: &str) -> String {
    let low = fold_plain(word);
    // Normalize common fleeting-vowel names.
    if low == "павел" || low.starts_with("павл") {
        return "павл".to_string();
    }
    if low == "лев" || low.starts_with("льв") {
        return "льв".to_string();
    }
    for end in [
        "ием", "еем", "ией", "иею", "ою", "ею", "ом", "ем", "ой", "ей", "ий", "ей", "ия", "ию",
        "ии", "ья", "ье", "ью", "а", "я", "у", "ю", "е", "и", "ы", "ь", "й",
    ] {
        if let Some(stem) = low.strip_suffix(end) {
            if stem.chars().count() >= 3 {
                return stem.to_string();
            }
        }
    }
    low
}

fn extract_cyrillic_signature(raw: &str) -> Option<PersonSignature> {
    let words = tokenize_person_words(raw);
    if words.len() < 2 || words.len() > 3 {
        return None;
    }
    let has_init = words.iter().any(|w| is_initial_token(w));

    // Case 1: Initials present ("Белоусов А.Г.", "А.Г. Белоусов", "Белоусов А.")
    if has_init {
        let non_inits: Vec<&String> = words.iter().filter(|w| !is_initial_token(w)).collect();
        let inits: Vec<char> = words
            .iter()
            .filter(|w| is_initial_token(w))
            .filter_map(|w| initial_char(w))
            .collect();
        if non_inits.len() != 1 || inits.is_empty() {
            return None;
        }
        let surn = non_inits[0];
        let gender = infer_surname_gender(surn);
        return Some(PersonSignature {
            script: PersonMatcherKind::CyrillicFio,
            surname_stem: Some(cyrillic_surname_stem(surn, gender)),
            name_stem: None,
            name_initial: inits.first().copied(),
            patr_stem: None,
            patr_initial: inits.get(1).copied(),
            gender,
        });
    }

    // Case 2: 3 words with patronymic ("Белоусова Аркадия Геннадьевича")
    if words.len() == 3 && is_cyrillic_patronymic(&words[2]) {
        let (patr_nom, gender) = normalize_cyrillic_patronymic(&words[2]);
        let surn_stem = cyrillic_surname_stem(&words[0], gender);
        return Some(PersonSignature {
            script: PersonMatcherKind::CyrillicFio,
            surname_stem: Some(surn_stem),
            name_stem: Some(cyrillic_name_stem(&words[1])),
            name_initial: initial_char(&words[1]),
            patr_stem: Some(fold_plain(&patr_nom)),
            patr_initial: initial_char(&patr_nom),
            gender,
        });
    }

    // Case 3: 2 words — Name + Patronymic ("Аркадий Геннадьевич")
    if words.len() == 2 && is_cyrillic_patronymic(&words[1]) {
        let (patr_nom, gender) = normalize_cyrillic_patronymic(&words[1]);
        return Some(PersonSignature {
            script: PersonMatcherKind::CyrillicFio,
            surname_stem: None,
            name_stem: Some(cyrillic_name_stem(&words[0])),
            name_initial: initial_char(&words[0]),
            patr_stem: Some(fold_plain(&patr_nom)),
            patr_initial: initial_char(&patr_nom),
            gender,
        });
    }

    // Case 4: 2 words — Name + Surname or Surname + Name ("Иван Петров", "Анна Петрова")
    if words.len() == 2 {
        let (name_w, surn_w) = if looks_like_cyrillic_surname(&words[1])
            && !looks_like_cyrillic_surname(&words[0])
        {
            (&words[0], &words[1])
        } else if looks_like_cyrillic_surname(&words[0]) && !looks_like_cyrillic_surname(&words[1])
        {
            (&words[1], &words[0])
        } else {
            (&words[0], &words[1])
        };
        let low_surn = fold_plain(surn_w);
        let gender = infer_surname_gender(surn_w).or_else(|| {
            if low_surn.ends_with("ова") || low_surn.ends_with("ева") || low_surn.ends_with("ина")
            {
                Some(PersonGender::Femn)
            } else {
                None
            }
        });
        return Some(PersonSignature {
            script: PersonMatcherKind::CyrillicFio,
            surname_stem: Some(cyrillic_surname_stem(surn_w, gender)),
            name_stem: Some(cyrillic_name_stem(name_w)),
            name_initial: initial_char(name_w),
            patr_stem: None,
            patr_initial: None,
            gender,
        });
    }

    None
}

fn extract_latin_signature(raw: &str) -> Option<PersonSignature> {
    let trimmed = raw.trim();
    // Handle "Smith, J." or "Smith, John"
    if let Some((surn_part, rest)) = trimmed.split_once(',') {
        let surn = surn_part.trim();
        let rest_words = tokenize_person_words(rest);
        if surn.is_empty() || surn.contains(' ') || rest_words.is_empty() {
            return None;
        }
        let first = &rest_words[0];
        return Some(PersonSignature {
            script: PersonMatcherKind::Latin,
            surname_stem: Some(surn.to_ascii_lowercase()),
            name_stem: if is_initial_token(first) {
                None
            } else {
                Some(first.to_ascii_lowercase())
            },
            name_initial: initial_char(first),
            patr_stem: None,
            patr_initial: rest_words.get(1).and_then(|w| initial_char(w)),
            gender: None,
        });
    }

    let words = tokenize_person_words(trimmed);
    if words.len() < 2 || words.len() > 3 {
        return None;
    }
    let last = words.last()?;
    if is_initial_token(last) {
        return None;
    }
    let first = &words[0];
    let middle_initial = if words.len() == 3 {
        initial_char(&words[1])
    } else {
        None
    };
    Some(PersonSignature {
        script: PersonMatcherKind::Latin,
        surname_stem: Some(last.to_ascii_lowercase()),
        name_stem: if is_initial_token(first) {
            None
        } else {
            Some(first.to_ascii_lowercase())
        },
        name_initial: initial_char(first),
        patr_stem: None,
        patr_initial: middle_initial,
        gender: None,
    })
}

/// Extracts a normalized person signature when `raw` matches an enabled script matcher.
pub fn extract_person_signature(
    raw: &str,
    matchers: &[PersonMatcherKind],
) -> Option<PersonSignature> {
    if has_cyrillic(raw) && matchers.contains(&PersonMatcherKind::CyrillicFio) {
        return extract_cyrillic_signature(raw);
    }
    if has_latin(raw) && !has_cyrillic(raw) && matchers.contains(&PersonMatcherKind::Latin) {
        return extract_latin_signature(raw);
    }
    None
}

/// Returns true when two person signatures unambiguously refer to the same person.
pub fn person_signatures_match(a: &PersonSignature, b: &PersonSignature) -> bool {
    if a.script != b.script {
        return false;
    }
    if let (Some(ga), Some(gb)) = (a.gender, b.gender) {
        if ga != gb {
            return false;
        }
    }
    if let (Some(ia), Some(ib)) = (a.name_initial, b.name_initial) {
        if ia != ib {
            return false;
        }
    }
    if let (Some(pa), Some(pb)) = (a.patr_initial, b.patr_initial) {
        if pa != pb {
            return false;
        }
    }
    if let (Some(na), Some(nb)) = (&a.name_stem, &b.name_stem) {
        if na != nb {
            return false;
        }
    }
    if let (Some(pa), Some(pb)) = (&a.patr_stem, &b.patr_stem) {
        if pa != pb {
            return false;
        }
    }
    if let (Some(sa), Some(sb)) = (&a.surname_stem, &b.surname_stem) {
        if sa != sb {
            return false;
        }
        // Matching surname + compatible name/patronymic (initials already verified non-conflicting).
        return a.name_initial.is_some() && b.name_initial.is_some();
    }
    // One side has no surname (e.g. "Аркадий Геннадьевич"): require both name_stem and patr_stem match.
    a.name_stem.is_some()
        && a.name_stem == b.name_stem
        && a.patr_stem.is_some()
        && a.patr_stem == b.patr_stem
}

/// Scores how complete a person mention is so fuller forms upgrade shorter ones.
pub fn person_fullness(sig: &PersonSignature) -> u8 {
    let mut score = 0u8;
    if sig.surname_stem.is_some() {
        score += 4;
    }
    if sig.name_stem.is_some() {
        score += 3;
    } else if sig.name_initial.is_some() {
        score += 1;
    }
    if sig.patr_stem.is_some() {
        score += 3;
    } else if sig.patr_initial.is_some() {
        score += 1;
    }
    score
}

/// Normalizes a full Russian FIO with patronymic to nominative case for clean
/// display in `SessionVault`; leaves other names and initials untouched.
pub fn normalize_person_display(raw: &str, matchers: &[PersonMatcherKind]) -> String {
    if !has_cyrillic(raw) || !matchers.contains(&PersonMatcherKind::CyrillicFio) {
        return raw.to_string();
    }
    let words = tokenize_person_words(raw);
    if words.iter().any(|w| is_initial_token(w)) {
        return raw.to_string();
    }
    if words.len() == 3 && is_cyrillic_patronymic(&words[2]) {
        let (patr, gender) = normalize_cyrillic_patronymic(&words[2]);
        let surn = normalize_cyrillic_surname(&words[0], gender);
        let name = normalize_cyrillic_given_name(&words[1], gender);
        return format!("{surn} {name} {patr}");
    }
    if words.len() == 2 && is_cyrillic_patronymic(&words[1]) {
        let (patr, gender) = normalize_cyrillic_patronymic(&words[1]);
        let name = normalize_cyrillic_given_name(&words[0], gender);
        return format!("{name} {patr}");
    }
    raw.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_universal_and_regional_checksums() {
        // Luhn & payment-network BIN
        assert!(validate_candidate(
            ValidatorKind::Luhn,
            "4276 3800 1234 5679"
        ));
        assert!(!validate_candidate(
            ValidatorKind::Luhn,
            "4276 3800 1234 5670"
        ));
        assert!(validate_candidate(
            ValidatorKind::CardBinLuhn,
            "4276 3800 1234 5679"
        ));
        assert!(validate_candidate(
            ValidatorKind::CardBinLuhn,
            "2202 2006 1234 5676"
        ));
        // Valid Luhn but unknown BIN 9999 must fail CardBinLuhn
        assert!(validate_candidate(
            ValidatorKind::Luhn,
            "9999 8888 7777 6668"
        ));
        assert!(!validate_candidate(
            ValidatorKind::CardBinLuhn,
            "9999 8888 7777 6668"
        ));

        // ISO 13616 IBAN mod-97
        assert!(validate_candidate(
            ValidatorKind::Iban,
            "DE89 3704 0044 0532 0130 00"
        ));
        assert!(validate_candidate(
            ValidatorKind::Iban,
            "GB82 WEST 1234 5698 7654 32"
        ));
        assert!(!validate_candidate(
            ValidatorKind::Iban,
            "DE89 3704 0044 0532 0130 01"
        ));

        // Russia: INN, SNILS, OGRN/OGRNIP, KPP
        assert!(validate_candidate(ValidatorKind::RuInn, "7707083893"));
        assert!(!validate_candidate(ValidatorKind::RuInn, "7707083894"));
        assert!(!validate_candidate(ValidatorKind::RuInn, "0007083893"));
        assert!(validate_candidate(ValidatorKind::RuInn, "500100732259"));
        assert!(!validate_candidate(ValidatorKind::RuInn, "500100732258"));

        assert!(validate_candidate(ValidatorKind::RuSnils, "112-233-445 95"));
        assert!(!validate_candidate(
            ValidatorKind::RuSnils,
            "112-233-445 96"
        ));

        assert!(validate_candidate(ValidatorKind::RuOgrn, "1027700132195"));
        assert!(!validate_candidate(ValidatorKind::RuOgrn, "1027700132196"));
        assert!(!validate_candidate(ValidatorKind::RuOgrn, "1700000000000"));
        assert!(validate_candidate(ValidatorKind::RuOgrn, "304500116000157"));
        assert!(!validate_candidate(
            ValidatorKind::RuOgrn,
            "304500116000158"
        ));

        assert!(validate_candidate(ValidatorKind::RuKppRegion, "773601001"));
        assert!(!validate_candidate(ValidatorKind::RuKppRegion, "003601001"));

        // US SSN & CN 18-char Resident ID
        assert!(validate_candidate(ValidatorKind::UsSsn, "123-45-6789"));
        assert!(!validate_candidate(ValidatorKind::UsSsn, "000-45-6789"));
        assert!(!validate_candidate(ValidatorKind::UsSsn, "666-45-6789"));
        assert!(!validate_candidate(ValidatorKind::UsSsn, "900-45-6789"));
        assert!(!validate_candidate(ValidatorKind::UsSsn, "123-00-6789"));
        assert!(!validate_candidate(ValidatorKind::UsSsn, "123-45-0000"));

        assert!(validate_candidate(
            ValidatorKind::CnId18,
            "11010519491231002X"
        ));
        assert!(!validate_candidate(
            ValidatorKind::CnId18,
            "110105194912310021"
        ));
    }

    #[test]
    fn canonical_keys_cluster_phones_requisites_and_multilocale_orgs() {
        let mut digits_cats = HashSet::new();
        digits_cats.insert("SNILS".to_string());
        digits_cats.insert("IBAN".to_string());
        let rules = ClusteringRules {
            digits_only_categories: digits_cats,
            org_legal_prefixes: vec!["ООО".into(), "LLC".into(), "GmbH".into(), "SARL".into()],
            phone_normalizer: PhoneNormalizerKind::Ru8To7,
            person_matchers: vec![PersonMatcherKind::Latin, PersonMatcherKind::CyrillicFio],
        };

        assert_eq!(
            canonical_vault_key("PHONE", "+7 (917) 555-34-12", &rules),
            canonical_vault_key("PHONE", "8-917-555-34-12", &rules)
        );
        assert_eq!(
            canonical_vault_key("EMAIL", "Alice@Corp.DE", &rules),
            canonical_vault_key("EMAIL", "alice@corp.de", &rules)
        );
        assert_eq!(
            canonical_vault_key("SNILS", "112-233-445 95", &rules),
            canonical_vault_key("SNILS", "11223344595", &rules)
        );
        assert_eq!(
            canonical_vault_key("ORG", "ООО «Ромашка»", &rules),
            canonical_vault_key("ORG", "\"Ромашка\"", &rules)
        );
        assert_eq!(
            canonical_vault_key("ORG", "Acme GmbH", &rules),
            canonical_vault_key("ORG", "Acme", &rules)
        );
        assert_eq!(
            canonical_vault_key("ORG", "Northstar LLC", &rules),
            canonical_vault_key("ORG", "Northstar", &rules)
        );
    }

    #[test]
    fn expands_org_legal_prefix_without_crossing_newlines() {
        let prefixes = vec!["ООО".into(), "АО".into(), "SARL".into()];
        let text = "Договор с ООО «Ромашка» и АО \"Волга\".";
        let start = text.find("Ромашка").unwrap();
        let end = start + "Ромашка".len();
        let (ns, ne) = expand_org_legal_prefix(text, start, end, &prefixes);
        assert_eq!(&text[ns..ne], "ООО «Ромашка»");

        let multiline = "ООО\n«Ромашка»";
        let ms = multiline.find("Ромашка").unwrap();
        let me = ms + "Ромашка".len();
        let (mns, mne) = expand_org_legal_prefix(multiline, ms, me, &prefixes);
        assert_eq!(&multiline[mns..mne], "Ромашка");
    }

    #[test]
    fn clusters_cyrillic_and_latin_person_variants_without_false_merges() {
        let both = [PersonMatcherKind::Latin, PersonMatcherKind::CyrillicFio];
        let full = extract_person_signature("Белоусова Аркадия Геннадьевича", &both).unwrap();
        let init = extract_person_signature("Белоусов А.Г.", &both).unwrap();
        let np = extract_person_signature("Аркадий Геннадьевич", &both).unwrap();
        assert!(person_signatures_match(&full, &init));
        assert!(person_signatures_match(&full, &np));
        assert!(person_fullness(&full) > person_fullness(&init));
        assert_eq!(
            normalize_person_display("Белоусова Аркадия Геннадьевича", &both),
            "Белоусов Аркадий Геннадьевич"
        );

        let ivan = extract_person_signature("Иван Петров", &both).unwrap();
        let sergey = extract_person_signature("Сергей Петров", &both).unwrap();
        let anna = extract_person_signature("Анна Петрова", &both).unwrap();
        assert!(!person_signatures_match(&ivan, &sergey));
        assert!(!person_signatures_match(&ivan, &anna));

        let john = extract_person_signature("John Smith", &both).unwrap();
        let j_smith = extract_person_signature("J. Smith", &both).unwrap();
        let jane = extract_person_signature("Jane Smith", &both).unwrap();
        let bob = extract_person_signature("Bob Smith", &both).unwrap();
        assert!(person_signatures_match(&john, &j_smith));
        assert!(!person_signatures_match(&john, &bob));
        assert!(!person_signatures_match(&john, &jane));
    }
}

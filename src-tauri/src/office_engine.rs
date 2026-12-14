use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read;
use std::path::Path;

use calamine::{open_workbook_auto, Data, Reader};
use quick_xml::events::Event;
use quick_xml::Reader as XmlReader;
use rust_xlsxwriter::{Format, Workbook};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::AppError;
use crate::masking::{self, DetectedSpan, MaskingPolicy, SessionVault};

const MAX_DOCUMENT_TEXT_CHARS: usize = 24_000;
const DEFAULT_SAMPLE_ROWS: usize = 15;
const MAX_SAMPLE_ROWS: usize = 50;
const DEFAULT_QUERY_LIMIT: usize = 50;
const MAX_QUERY_LIMIT: usize = 200;

/// Returns a deterministic DLP category when a column header names a sensitive
/// business or personal entity (Russian or English).
pub fn auto_sensitive_category(header: &str) -> Option<&'static str> {
    let lower = header.trim().to_lowercase();
    if lower.is_empty() {
        return None;
    }
    let rules: [(&[&str], &str); 10] = [
        (&["email", "e-mail", "почт", "mail"], "EMAIL"),
        (&["телефон", "тел.", "phone", "mobile", "моб"], "PHONE"),
        (
            &[
                "инн",
                "кпп",
                "огрн",
                "снилс",
                "паспорт",
                "tax_id",
                "tax id",
                "tin",
                "ssn",
            ],
            "TAX_ID",
        ),
        (
            &["договор", "контракт", "соглашен", "contract", "agreement"],
            "CONTRACT",
        ),
        (
            &[
                "клиент",
                "покупател",
                "заказчик",
                "контрагент",
                "сеть",
                "client",
                "customer",
                "counterparty",
                "buyer",
                "retailer",
            ],
            "CLIENT",
        ),
        (
            &["бренд", "марка", "торговая марка", "brand", "trademark"],
            "BRAND",
        ),
        (
            &[
                "склад",
                "хаб",
                "филиал",
                "депо",
                "warehouse",
                "depot",
                "hub",
                "branch",
                "plant",
            ],
            "WAREHOUSE",
        ),
        (
            &[
                "фио",
                "менеджер",
                "контакт",
                "сотрудник",
                "ответствен",
                "директор",
                "руководител",
                "person",
                "employee",
                "manager",
                "owner",
                "contact",
                "full_name",
                "fullname",
            ],
            "PERSON",
        ),
        (
            &[
                "организац",
                "компани",
                "поставщик",
                "перевозчик",
                "юрлиц",
                "company",
                "organization",
                "vendor",
                "supplier",
                "carrier",
            ],
            "ORG",
        ),
        (
            &[
                "город",
                "регион",
                "адрес",
                "област",
                "city",
                "address",
                "region",
                "location",
            ],
            "LOC",
        ),
    ];
    for (needles, category) in rules {
        if needles.iter().any(|needle| lower.contains(needle)) {
            return Some(category);
        }
    }
    None
}

#[derive(Debug, Clone)]
pub struct LoadedTable {
    pub sheets: Vec<String>,
    pub active_sheet: String,
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

pub fn is_spreadsheet_ext(ext: &str) -> bool {
    matches!(ext, "xlsx" | "xls" | "xlsm" | "xlsb" | "ods")
}

pub fn is_delimited_ext(ext: &str) -> bool {
    matches!(ext, "csv" | "tsv")
}

fn ext_lower(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_lowercase()
}

fn data_to_string(cell: &Data) -> String {
    match cell {
        Data::Empty => String::new(),
        Data::String(s) => s.clone(),
        Data::Float(f) => {
            if f.fract() == 0.0 && f.abs() < 1e15 {
                format!("{}", *f as i64)
            } else {
                format!("{f}")
            }
        }
        Data::Int(i) => i.to_string(),
        Data::Bool(b) => b.to_string(),
        Data::DateTime(dt) => dt.to_string(),
        Data::DateTimeIso(s) => s.clone(),
        Data::DurationIso(s) => s.clone(),
        Data::Error(e) => format!("#{e:?}"),
    }
}

/// Detects `,` vs `;` vs `\t` delimiter for CSV/TSV files (Russian Excel exports `;`).
fn detect_delimiter(path: &Path, ext: &str) -> Result<u8, AppError> {
    if ext == "tsv" {
        return Ok(b'\t');
    }
    let mut file = std::fs::File::open(path)?;
    let mut buf = [0u8; 4096];
    let n = file.read(&mut buf)?;
    let sample = String::from_utf8_lossy(&buf[..n]);
    let first_line = sample.lines().next().unwrap_or("");
    let commas = first_line.matches(',').count();
    let semicolons = first_line.matches(';').count();
    let tabs = first_line.matches('\t').count();
    if semicolons > commas && semicolons >= tabs {
        Ok(b';')
    } else if tabs > commas && tabs > semicolons {
        Ok(b'\t')
    } else {
        Ok(b',')
    }
}

pub fn load_table(path: &Path, sheet: Option<&str>) -> Result<LoadedTable, AppError> {
    let ext = ext_lower(path);
    if is_spreadsheet_ext(&ext) {
        let mut workbook = open_workbook_auto(path).map_err(|e| {
            AppError::Other(format!(
                "Could not open spreadsheet {}: {e}",
                path.display()
            ))
        })?;
        let sheets = workbook.sheet_names().to_vec();
        if sheets.is_empty() {
            return Err(AppError::Other("Spreadsheet has no worksheets".into()));
        }
        let active_sheet = match sheet.map(str::trim).filter(|s| !s.is_empty()) {
            Some(wanted) => {
                if sheets.iter().any(|s| s == wanted) {
                    wanted.to_string()
                } else {
                    return Err(AppError::Other(format!(
                        "Sheet '{wanted}' not found. Available sheets: {}",
                        sheets.join(", ")
                    )));
                }
            }
            None => sheets[0].clone(),
        };
        let range = workbook
            .worksheet_range(&active_sheet)
            .map_err(|e| AppError::Other(format!("Failed to read sheet '{active_sheet}': {e}")))?;

        let mut iter = range.rows();
        let Some(header_row) = iter.next() else {
            return Ok(LoadedTable {
                sheets,
                active_sheet,
                headers: Vec::new(),
                rows: Vec::new(),
            });
        };
        let headers: Vec<String> = header_row
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let s = data_to_string(c).trim().to_string();
                if s.is_empty() {
                    format!("col_{}", i + 1)
                } else {
                    s
                }
            })
            .collect();
        let col_count = headers.len();
        let mut rows = Vec::new();
        for row in iter {
            let values: Vec<String> = (0..col_count)
                .map(|i| row.get(i).map(data_to_string).unwrap_or_default())
                .collect();
            if values.iter().all(|v| v.trim().is_empty()) {
                continue;
            }
            rows.push(values);
        }
        return Ok(LoadedTable {
            sheets,
            active_sheet,
            headers,
            rows,
        });
    }

    if is_delimited_ext(&ext) {
        let delimiter = detect_delimiter(path, &ext)?;
        let mut reader = csv::ReaderBuilder::new()
            .delimiter(delimiter)
            .flexible(true)
            .from_path(path)
            .map_err(|e| {
                AppError::Other(format!(
                    "Could not read delimited file {}: {e}",
                    path.display()
                ))
            })?;
        let headers: Vec<String> = reader
            .headers()
            .map_err(|e| AppError::Other(format!("Could not read headers: {e}")))?
            .iter()
            .enumerate()
            .map(|(i, h)| {
                // Strip UTF-8 BOM from first header cell (common in Excel CSV exports).
                let clean = h.trim_start_matches('\u{feff}').trim();
                if clean.is_empty() {
                    format!("col_{}", i + 1)
                } else {
                    clean.to_string()
                }
            })
            .collect();
        let col_count = headers.len();
        let mut rows = Vec::new();
        for record in reader.records() {
            let record = record.map_err(|e| AppError::Other(format!("CSV parse error: {e}")))?;
            let values: Vec<String> = (0..col_count)
                .map(|i| record.get(i).unwrap_or_default().to_string())
                .collect();
            if values.iter().all(|v| v.trim().is_empty()) {
                continue;
            }
            rows.push(values);
        }
        return Ok(LoadedTable {
            sheets: vec!["default".to_string()],
            active_sheet: "default".to_string(),
            headers,
            rows,
        });
    }

    Err(AppError::Other(format!(
        "Unsupported tabular format: .{}",
        ext
    )))
}

pub fn extract_docx_text(path: &Path) -> Result<String, AppError> {
    let file = std::fs::File::open(path)?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| AppError::Other(format!("Invalid DOCX archive {}: {e}", path.display())))?;
    let mut doc_xml = String::new();
    archive
        .by_name("word/document.xml")
        .map_err(|e| AppError::Other(format!("Missing word/document.xml: {e}")))?
        .read_to_string(&mut doc_xml)?;

    let mut reader = XmlReader::from_str(&doc_xml);
    let mut buf = Vec::new();
    let mut out = String::new();
    let mut in_cell = false;
    let mut cell_index = 0usize;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let name = e.name();
                let local: &str = name.as_ref();
                if local.ends_with(":tc") || local == "tc" {
                    if cell_index > 0 {
                        out.push_str(" | ");
                    }
                    in_cell = true;
                    cell_index += 1;
                } else if local.ends_with(":tr") || local == "tr" {
                    cell_index = 0;
                }
            }
            Ok(Event::End(e)) => {
                let name = e.name();
                let local: &str = name.as_ref();
                if local.ends_with(":tc") || local == "tc" {
                    in_cell = false;
                } else if local.ends_with(":tr")
                    || local == "tr"
                    || ((local.ends_with(":p") || local == "p") && !in_cell)
                {
                    out.push('\n');
                }
            }
            Ok(Event::Text(t)) => {
                let decoded = t.xml_content(Default::default());
                out.push_str(&decoded);
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                return Err(AppError::Other(format!("DOCX XML parse error: {e}")));
            }
            _ => {}
        }
        buf.clear();
    }

    // Collapse excessive blank lines while keeping paragraph structure.
    let cleaned = out
        .lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n");
    Ok(cleaned.trim().to_string())
}

pub fn extract_pdf_text(path: &Path) -> Result<String, AppError> {
    pdf_extract::extract_text(path)
        .map(|s| s.trim().to_string())
        .map_err(|e| {
            AppError::Other(format!(
                "Failed to extract PDF text from {}: {e}",
                path.display()
            ))
        })
}

fn parse_number(raw: &str) -> Option<f64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    // Accept Russian formatted numbers like "1 540,50" or "89,50" or "12400".
    let compact: String = trimmed
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '\u{00a0}')
        .collect();
    if let Ok(n) = compact.parse::<f64>() {
        return Some(n);
    }
    if compact.contains(',') && !compact.contains('.') {
        if let Ok(n) = compact.replace(',', ".").parse::<f64>() {
            return Some(n);
        }
    }
    None
}

fn infer_column_type(rows: &[Vec<String>], col: usize) -> &'static str {
    let mut non_empty = 0usize;
    let mut numeric = 0usize;
    for row in rows.iter().take(200) {
        let cell = row.get(col).map(String::as_str).unwrap_or("").trim();
        if cell.is_empty() {
            continue;
        }
        non_empty += 1;
        if parse_number(cell).is_some() {
            numeric += 1;
        }
    }
    if non_empty > 0 && numeric * 10 >= non_empty * 8 {
        "number"
    } else {
        "text"
    }
}

fn build_protected_column_map(
    headers: &[String],
    explicit_mask_columns: &[String],
    policy: &MaskingPolicy,
) -> HashMap<usize, String> {
    let mut map = HashMap::new();
    if !policy.reversible {
        return map;
    }
    let explicit: HashSet<String> = explicit_mask_columns
        .iter()
        .map(|c| c.trim().to_lowercase())
        .collect();
    for (idx, header) in headers.iter().enumerate() {
        if let Some(cat) = auto_sensitive_category(header) {
            map.insert(idx, cat.to_string());
        } else if explicit.contains(&header.trim().to_lowercase()) {
            map.insert(idx, header.to_string());
        }
    }
    map
}

fn mask_cell(
    raw: &str,
    protected_category: Option<&str>,
    policy: &MaskingPolicy,
    vault: &mut SessionVault,
) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if policy.reversible {
        if let Some(cat) = protected_category {
            return vault.token_for(trimmed, cat, "table");
        }
        return masking::mask_with_vault::<fn(&str) -> Vec<DetectedSpan>>(raw, policy, vault, None)
            .text;
    }
    masking::mask_with(raw, policy).text
}

pub fn inspect_document(
    path: &Path,
    sheet: Option<&str>,
    sample_rows: Option<usize>,
    policy: &MaskingPolicy,
    vault: &mut SessionVault,
    config_dir: Option<&Path>,
) -> Result<Value, AppError> {
    let ext = ext_lower(path);
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_string();

    if is_spreadsheet_ext(&ext) || is_delimited_ext(&ext) {
        let table = load_table(path, sheet)?;
        let protected = build_protected_column_map(&table.headers, &[], policy);
        let limit = sample_rows
            .unwrap_or(DEFAULT_SAMPLE_ROWS)
            .clamp(1, MAX_SAMPLE_ROWS);

        let columns: Vec<Value> = table
            .headers
            .iter()
            .enumerate()
            .map(|(i, h)| {
                json!({
                    "name": h,
                    "type": infer_column_type(&table.rows, i),
                    "protectedCategory": protected.get(&i),
                })
            })
            .collect();

        let sample: Vec<Vec<String>> = table
            .rows
            .iter()
            .take(limit)
            .map(|row| {
                row.iter()
                    .enumerate()
                    .map(|(i, cell)| {
                        mask_cell(cell, protected.get(&i).map(String::as_str), policy, vault)
                    })
                    .collect()
            })
            .collect();

        return Ok(json!({
            "kind": "table",
            "fileName": file_name,
            "format": ext,
            "sheets": table.sheets,
            "activeSheet": table.active_sheet,
            "totalRows": table.rows.len(),
            "totalColumns": table.headers.len(),
            "columns": columns,
            "sampleRows": sample,
            "reversibleActive": policy.reversible,
        }));
    }

    if ext == "pdf" || ext == "docx" || ext == "pptx" {
        let raw_text = match ext.as_str() {
            "pdf" => extract_pdf_text(path)?,
            "pptx" => extract_pptx_text(path)?,
            _ => extract_docx_text(path)?,
        };
        let total_chars = raw_text.chars().count();
        let truncated_slice: String = raw_text.chars().take(MAX_DOCUMENT_TEXT_CHARS).collect();
        let masked_text = if policy.reversible {
            if policy.smart_entities {
                if let Some(cfg) = config_dir {
                    if crate::smart_dlp::status(cfg).installed {
                        masking::mask_with_vault(
                            &truncated_slice,
                            policy,
                            vault,
                            Some(|slice: &str| {
                                crate::smart_dlp::detect_entities(cfg, slice).unwrap_or_default()
                            }),
                        )
                        .text
                    } else {
                        masking::mask_with_vault::<fn(&str) -> Vec<DetectedSpan>>(
                            &truncated_slice,
                            policy,
                            vault,
                            None,
                        )
                        .text
                    }
                } else {
                    masking::mask_with_vault::<fn(&str) -> Vec<DetectedSpan>>(
                        &truncated_slice,
                        policy,
                        vault,
                        None,
                    )
                    .text
                }
            } else {
                masking::mask_with_vault::<fn(&str) -> Vec<DetectedSpan>>(
                    &truncated_slice,
                    policy,
                    vault,
                    None,
                )
                .text
            }
        } else {
            masking::mask_with(&truncated_slice, policy).text
        };

        return Ok(json!({
            "kind": "document",
            "fileName": file_name,
            "format": ext,
            "totalChars": total_chars,
            "truncated": total_chars > MAX_DOCUMENT_TEXT_CHARS,
            "text": masked_text,
            "reversibleActive": policy.reversible,
        }));
    }

    Err(AppError::Other(format!(
        "Unsupported document format '.{ext}'. Supported: xlsx, xls, xlsm, xlsb, ods, csv, tsv, pdf, docx, pptx"
    )))
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableFilter {
    pub column: String,
    pub op: String,
    pub value: Value,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableAggregation {
    pub column: String,
    pub op: String,
    #[serde(default)]
    pub alias: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableQuery {
    #[serde(default)]
    pub sheet: Option<String>,
    #[serde(default)]
    pub filters: Vec<TableFilter>,
    #[serde(default)]
    pub group_by: Vec<String>,
    #[serde(default)]
    pub aggregations: Vec<TableAggregation>,
    #[serde(default)]
    pub select: Vec<String>,
    #[serde(default)]
    pub sort_by: Option<String>,
    #[serde(default)]
    pub sort_desc: bool,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub mask_columns: Vec<String>,
}

fn resolve_col_index(headers: &[String], wanted: &str) -> Result<usize, AppError> {
    let target = wanted.trim();
    headers
        .iter()
        .position(|h| h == target)
        .or_else(|| {
            let lower = target.to_lowercase();
            headers.iter().position(|h| h.to_lowercase() == lower)
        })
        .ok_or_else(|| {
            AppError::Other(format!(
                "Column '{target}' not found. Available columns: {}",
                headers.join(", ")
            ))
        })
}

fn value_as_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn matches_filter(cell: &str, op: &str, target_str: &str) -> bool {
    let cell_trim = cell.trim();
    let target_trim = target_str.trim();
    match op.to_lowercase().as_str() {
        "eq" | "=" | "==" => {
            if let (Some(a), Some(b)) = (parse_number(cell_trim), parse_number(target_trim)) {
                (a - b).abs() < 1e-9
            } else {
                cell_trim.to_lowercase() == target_trim.to_lowercase()
            }
        }
        "neq" | "!=" => !matches_filter(cell_trim, "eq", target_trim),
        "contains" => cell_trim
            .to_lowercase()
            .contains(&target_trim.to_lowercase()),
        "gt" | ">" => match (parse_number(cell_trim), parse_number(target_trim)) {
            (Some(a), Some(b)) => a > b,
            _ => cell_trim > target_trim,
        },
        "gte" | ">=" => match (parse_number(cell_trim), parse_number(target_trim)) {
            (Some(a), Some(b)) => a >= b,
            _ => cell_trim >= target_trim,
        },
        "lt" | "<" => match (parse_number(cell_trim), parse_number(target_trim)) {
            (Some(a), Some(b)) => a < b,
            _ => cell_trim < target_trim,
        },
        "lte" | "<=" => match (parse_number(cell_trim), parse_number(target_trim)) {
            (Some(a), Some(b)) => a <= b,
            _ => cell_trim <= target_trim,
        },
        _ => false,
    }
}

enum AggState {
    Sum(f64),
    Avg(f64, usize),
    Min(Option<f64>),
    Max(Option<f64>),
    Count(usize),
    CountDistinct(HashSet<String>),
}

impl AggState {
    fn new(op: &str) -> Result<Self, AppError> {
        match op.to_lowercase().as_str() {
            "sum" => Ok(Self::Sum(0.0)),
            "avg" | "mean" => Ok(Self::Avg(0.0, 0)),
            "min" => Ok(Self::Min(None)),
            "max" => Ok(Self::Max(None)),
            "count" => Ok(Self::Count(0)),
            "count_distinct" | "distinct" => Ok(Self::CountDistinct(HashSet::new())),
            other => Err(AppError::Other(format!(
                "Unknown aggregation op '{other}'. Use sum, avg, min, max, count, count_distinct"
            ))),
        }
    }

    fn push(&mut self, cell: &str) {
        match self {
            Self::Sum(acc) => {
                if let Some(n) = parse_number(cell) {
                    *acc += n;
                }
            }
            Self::Avg(sum, cnt) => {
                if let Some(n) = parse_number(cell) {
                    *sum += n;
                    *cnt += 1;
                }
            }
            Self::Min(cur) => {
                if let Some(n) = parse_number(cell) {
                    *cur = Some(cur.map_or(n, |prev| prev.min(n)));
                }
            }
            Self::Max(cur) => {
                if let Some(n) = parse_number(cell) {
                    *cur = Some(cur.map_or(n, |prev| prev.max(n)));
                }
            }
            Self::Count(cnt) => {
                if !cell.trim().is_empty() {
                    *cnt += 1;
                }
            }
            Self::CountDistinct(set) => {
                let t = cell.trim();
                if !t.is_empty() {
                    set.insert(t.to_string());
                }
            }
        }
    }

    fn finish(self) -> Value {
        match self {
            Self::Sum(v) => json!(round2(v)),
            Self::Avg(sum, cnt) => {
                if cnt == 0 {
                    Value::Null
                } else {
                    json!(round2(sum / cnt as f64))
                }
            }
            Self::Min(v) => v.map(|n| json!(round2(n))).unwrap_or(Value::Null),
            Self::Max(v) => v.map(|n| json!(round2(n))).unwrap_or(Value::Null),
            Self::Count(c) => json!(c),
            Self::CountDistinct(set) => json!(set.len()),
        }
    }
}

fn round2(n: f64) -> f64 {
    (n * 100.0).round() / 100.0
}

pub fn query_table(
    path: &Path,
    query: &TableQuery,
    policy: &MaskingPolicy,
    vault: &mut SessionVault,
) -> Result<Value, AppError> {
    let table = load_table(path, query.sheet.as_deref())?;
    let total_input_rows = table.rows.len();
    let protected = build_protected_column_map(&table.headers, &query.mask_columns, policy);

    // Resolve filters and unmask any `{{PLACEHOLDER_N}}` values locally so the
    // cloud model can filter by `{{CLIENT_1}}` without knowing the real name!
    let mut resolved_filters: Vec<(usize, String, String)> =
        Vec::with_capacity(query.filters.len());
    for f in &query.filters {
        let idx = resolve_col_index(&table.headers, &f.column)?;
        let raw_val = value_as_string(&f.value);
        let unmasked_val = if policy.reversible {
            vault.unmask(&raw_val)
        } else {
            raw_val
        };
        resolved_filters.push((idx, f.op.clone(), unmasked_val));
    }

    let matched_rows: Vec<&Vec<String>> = table
        .rows
        .iter()
        .filter(|row| {
            resolved_filters.iter().all(|(col, op, val)| {
                let cell = row.get(*col).map(String::as_str).unwrap_or("");
                matches_filter(cell, op, val)
            })
        })
        .collect();
    let matched_count = matched_rows.len();
    let limit = query
        .limit
        .unwrap_or(DEFAULT_QUERY_LIMIT)
        .clamp(1, MAX_QUERY_LIMIT);

    let (out_columns, mut out_rows): (Vec<String>, Vec<Vec<Value>>) =
        if !query.group_by.is_empty() || !query.aggregations.is_empty() {
            let group_indices: Vec<usize> = query
                .group_by
                .iter()
                .map(|c| resolve_col_index(&table.headers, c))
                .collect::<Result<_, _>>()?;
            let agg_specs: Vec<(usize, String, String)> = query
                .aggregations
                .iter()
                .map(|a| {
                    let idx = if a.column == "*" {
                        usize::MAX
                    } else {
                        resolve_col_index(&table.headers, &a.column)?
                    };
                    let alias = a
                        .alias
                        .clone()
                        .unwrap_or_else(|| format!("{}_{}", a.op.to_lowercase(), a.column));
                    Ok::<_, AppError>((idx, a.op.clone(), alias))
                })
                .collect::<Result<_, _>>()?;

            let mut groups: BTreeMap<Vec<String>, Vec<AggState>> = BTreeMap::new();
            for row in &matched_rows {
                let key: Vec<String> = group_indices
                    .iter()
                    .map(|&idx| row.get(idx).cloned().unwrap_or_default())
                    .collect();
                let entry = groups.entry(key).or_insert_with(|| {
                    agg_specs
                        .iter()
                        .map(|(_, op, _)| AggState::new(op).expect("validated op"))
                        .collect()
                });
                for (slot, (col_idx, _, _)) in entry.iter_mut().zip(agg_specs.iter()) {
                    let val = if *col_idx == usize::MAX {
                        "1"
                    } else {
                        row.get(*col_idx).map(String::as_str).unwrap_or("")
                    };
                    slot.push(val);
                }
            }

            let mut cols: Vec<String> = group_indices
                .iter()
                .map(|&i| table.headers[i].clone())
                .collect();
            for (_, _, alias) in &agg_specs {
                cols.push(alias.clone());
            }

            let mut rows_out = Vec::with_capacity(groups.len());
            for (key, aggs) in groups {
                let mut row_vals = Vec::with_capacity(cols.len());
                for (&col_idx, raw_key) in group_indices.iter().zip(key.iter()) {
                    let masked = mask_cell(
                        raw_key,
                        protected.get(&col_idx).map(String::as_str),
                        policy,
                        vault,
                    );
                    row_vals.push(Value::String(masked));
                }
                for agg in aggs {
                    row_vals.push(agg.finish());
                }
                rows_out.push(row_vals);
            }
            (cols, rows_out)
        } else {
            let selected_indices: Vec<usize> = if query.select.is_empty() {
                (0..table.headers.len()).collect()
            } else {
                query
                    .select
                    .iter()
                    .map(|c| resolve_col_index(&table.headers, c))
                    .collect::<Result<_, _>>()?
            };
            let cols: Vec<String> = selected_indices
                .iter()
                .map(|&i| table.headers[i].clone())
                .collect();
            let rows_out: Vec<Vec<Value>> = matched_rows
                .iter()
                .map(|row| {
                    selected_indices
                        .iter()
                        .map(|&i| {
                            let raw = row.get(i).map(String::as_str).unwrap_or("");
                            if let Some(cat) = protected.get(&i) {
                                Value::String(mask_cell(raw, Some(cat.as_str()), policy, vault))
                            } else if let Some(num) = parse_number(raw) {
                                json!(num)
                            } else {
                                Value::String(mask_cell(raw, None, policy, vault))
                            }
                        })
                        .collect()
                })
                .collect();
            (cols, rows_out)
        };

    // Sort output rows if requested.
    if let Some(sort_col) = query
        .sort_by
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Ok(sort_idx) = resolve_col_index(&out_columns, sort_col) {
            out_rows.sort_by(|a, b| {
                let va = a.get(sort_idx);
                let vb = b.get(sort_idx);
                let ord = compare_json_values(va, vb);
                if query.sort_desc {
                    ord.reverse()
                } else {
                    ord
                }
            });
        }
    }

    let total_result_rows = out_rows.len();
    out_rows.truncate(limit);

    let masked_column_names: Vec<String> = protected
        .keys()
        .filter_map(|&idx| table.headers.get(idx).cloned())
        .collect();

    Ok(json!({
        "activeSheet": table.active_sheet,
        "totalInputRows": total_input_rows,
        "matchedRows": matched_count,
        "totalResultRows": total_result_rows,
        "returnedRows": out_rows.len(),
        "columns": out_columns,
        "rows": out_rows,
        "maskedColumns": masked_column_names,
        "reversibleActive": policy.reversible,
    }))
}

fn compare_json_values(a: Option<&Value>, b: Option<&Value>) -> std::cmp::Ordering {
    match (a, b) {
        (Some(Value::Number(na)), Some(Value::Number(nb))) => na
            .as_f64()
            .unwrap_or(0.0)
            .partial_cmp(&nb.as_f64().unwrap_or(0.0))
            .unwrap_or(std::cmp::Ordering::Equal),
        (Some(va), Some(vb)) => value_as_string(va).cmp(&value_as_string(vb)),
        (None, Some(_)) => std::cmp::Ordering::Less,
        (Some(_), None) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteSheetSpec {
    pub name: String,
    #[serde(default)]
    pub headers: Vec<String>,
    #[serde(default)]
    pub rows: Vec<Vec<Value>>,
}

/// Writes a native `.xlsx` workbook with real Excel formulas (`=SUM(...)`),
/// bold headers, autofitted columns, and automatic local unmasking from `vault`.
pub fn write_xlsx(
    output_path: &Path,
    sheets: &[WriteSheetSpec],
    vault: &SessionVault,
    reversible: bool,
) -> Result<Value, AppError> {
    if sheets.is_empty() {
        return Err(AppError::Other("At least one sheet is required".into()));
    }
    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    let mut workbook = Workbook::new();
    let header_fmt = Format::new().set_bold();
    let mut total_rows = 0usize;
    let mut unmasked_cells = 0usize;

    for (idx, spec) in sheets.iter().enumerate() {
        let raw_name = if spec.name.trim().is_empty() {
            format!("Sheet{}", idx + 1)
        } else {
            spec.name.trim().to_string()
        };
        let sheet_name = if reversible {
            vault.unmask(&raw_name)
        } else {
            raw_name
        };
        // Excel sheet names are max 31 chars and cannot contain []:*?/\
        let safe_name: String = sheet_name
            .chars()
            .filter(|c| !matches!(c, '[' | ']' | ':' | '*' | '?' | '/' | '\\'))
            .take(31)
            .collect();
        let ws = workbook.add_worksheet();
        if !safe_name.is_empty() {
            ws.set_name(&safe_name)
                .map_err(|e| AppError::Other(format!("Invalid sheet name '{safe_name}': {e}")))?;
        }

        let mut row_cursor: u32 = 0;
        if !spec.headers.is_empty() {
            for (c, header) in spec.headers.iter().enumerate() {
                let text = if reversible {
                    let u = vault.unmask(header);
                    if u != *header {
                        unmasked_cells += 1;
                    }
                    u
                } else {
                    header.clone()
                };
                ws.write_string_with_format(row_cursor, c as u16, &text, &header_fmt)
                    .map_err(|e| AppError::Other(format!("Failed writing header cell: {e}")))?;
            }
            row_cursor += 1;
        }

        for row in &spec.rows {
            for (c, cell) in row.iter().enumerate() {
                let col = c as u16;
                match cell {
                    Value::Null => {}
                    Value::Bool(b) => {
                        ws.write_boolean(row_cursor, col, *b).map_err(|e| {
                            AppError::Other(format!("Failed writing bool cell: {e}"))
                        })?;
                    }
                    Value::Number(n) => {
                        if let Some(f) = n.as_f64() {
                            ws.write_number(row_cursor, col, f).map_err(|e| {
                                AppError::Other(format!("Failed writing number cell: {e}"))
                            })?;
                        }
                    }
                    Value::String(s) => {
                        let resolved = if reversible {
                            let u = vault.unmask(s);
                            if u != *s {
                                unmasked_cells += 1;
                            }
                            u
                        } else {
                            s.clone()
                        };
                        if resolved.starts_with('=') {
                            ws.write_formula(row_cursor, col, resolved.as_str())
                                .map_err(|e| {
                                    AppError::Other(format!("Failed writing formula cell: {e}"))
                                })?;
                        } else {
                            ws.write_string(row_cursor, col, &resolved).map_err(|e| {
                                AppError::Other(format!("Failed writing string cell: {e}"))
                            })?;
                        }
                    }
                    other => {
                        let s = other.to_string();
                        let resolved = if reversible { vault.unmask(&s) } else { s };
                        ws.write_string(row_cursor, col, &resolved)
                            .map_err(|e| AppError::Other(format!("Failed writing cell: {e}")))?;
                    }
                }
            }
            row_cursor += 1;
            total_rows += 1;
        }
        ws.autofit();
    }

    workbook
        .save(output_path)
        .map_err(|e| AppError::Other(format!("Failed saving {}: {e}", output_path.display())))?;

    Ok(json!({
        "outputPath": output_path.display().to_string(),
        "sheetsWritten": sheets.len(),
        "totalRows": total_rows,
        "unmaskedCells": unmasked_cells,
    }))
}

/// Restores reversible vault placeholders inside a local deliverable file
/// (`.html`, `.md`, `.csv`, `.txt`, `.json`) without returning raw values to the LLM.
pub fn unmask_file(
    input_path: &Path,
    output_path: &Path,
    vault: &SessionVault,
) -> Result<Value, AppError> {
    let content = std::fs::read_to_string(input_path).map_err(|e| {
        AppError::Other(format!(
            "Could not read UTF-8 file {}: {e}",
            input_path.display()
        ))
    })?;
    let restored = vault.unmask(&content);
    let changed = restored != content;
    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(output_path, restored.as_bytes())?;
    Ok(json!({
        "outputPath": output_path.display().to_string(),
        "restored": changed,
        "bytesWritten": restored.len(),
    }))
}

/// Extracts slide text from a `.pptx` archive (`ppt/slides/slide*.xml`).
pub fn extract_pptx_text(path: &Path) -> Result<String, AppError> {
    let file = std::fs::File::open(path)?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| AppError::Other(format!("Could not open PPTX archive: {e}")))?;

    let mut slide_entries: Vec<(u32, String)> = Vec::new();
    for idx in 0..archive.len() {
        let Ok(entry) = archive.by_index(idx) else {
            continue;
        };
        let Ok(raw_name) = entry.name() else {
            continue;
        };
        let name = raw_name.to_string();
        if let Some(rest) = name.strip_prefix("ppt/slides/slide") {
            if let Some(num_str) = rest.strip_suffix(".xml") {
                if let Ok(num) = num_str.parse::<u32>() {
                    slide_entries.push((num, name));
                }
            }
        }
    }
    slide_entries.sort_by_key(|(num, _)| *num);
    if slide_entries.is_empty() {
        return Err(AppError::Other("PPTX archive contains no slides".into()));
    }

    let mut out = String::new();
    for (num, entry_name) in slide_entries {
        let mut xml = String::new();
        archive
            .by_name(&entry_name)
            .map_err(|e| AppError::Other(format!("Could not read {entry_name}: {e}")))?
            .read_to_string(&mut xml)?;

        let mut reader = XmlReader::from_str(&xml);
        reader.config_mut().trim_text(false);
        let mut slide_text = String::new();
        let mut in_text = false;
        let mut buf = Vec::new();
        loop {
            match reader.read_event_into(&mut buf) {
                Ok(Event::Start(ref e)) => {
                    let name = e.name();
                    let local: &str = name.as_ref();
                    if local.ends_with(":t") || local == "t" {
                        in_text = true;
                    }
                }
                Ok(Event::End(ref e)) => {
                    let name = e.name();
                    let local: &str = name.as_ref();
                    if local.ends_with(":t") || local == "t" {
                        in_text = false;
                    } else if (local.ends_with(":p") || local == "p") && !slide_text.ends_with('\n')
                    {
                        slide_text.push('\n');
                    }
                }
                Ok(Event::Text(t)) if in_text => {
                    let decoded = t.xml_content(Default::default());
                    slide_text.push_str(&decoded);
                }
                Ok(Event::Eof) => break,
                Err(err) => {
                    return Err(AppError::Other(format!(
                        "Malformed PPTX slide XML ({entry_name}): {err}"
                    )))
                }
                _ => {}
            }
            buf.clear();
        }
        let trimmed = slide_text.trim();
        if !trimmed.is_empty() {
            if !out.is_empty() {
                out.push_str("\n\n");
            }
            out.push_str(&format!("--- Slide {num} ---\n{trimmed}"));
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WriteDocxTable {
    #[serde(default)]
    pub headers: Vec<String>,
    #[serde(default)]
    pub rows: Vec<Vec<String>>,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WriteDocxSection {
    #[serde(default)]
    pub heading: Option<String>,
    #[serde(default)]
    pub paragraphs: Vec<String>,
    #[serde(default)]
    pub bullets: Vec<String>,
    #[serde(default)]
    pub table: Option<WriteDocxTable>,
}

fn xml_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn docx_paragraph(text: &str, bold: bool, font_size_half_pt: Option<u32>, bullet: bool) -> String {
    let mut p_pr = String::new();
    if bullet {
        p_pr.push_str("<w:pPr><w:ind w:left=\"360\"/></w:pPr>");
    }
    let mut r_pr = String::new();
    if bold || font_size_half_pt.is_some() {
        r_pr.push_str("<w:rPr>");
        if bold {
            r_pr.push_str("<w:b/>");
        }
        if let Some(sz) = font_size_half_pt {
            r_pr.push_str(&format!("<w:sz w:val=\"{sz}\"/><w:szCs w:val=\"{sz}\"/>"));
        }
        r_pr.push_str("</w:rPr>");
    }
    let display = if bullet {
        format!("• {text}")
    } else {
        text.to_string()
    };
    let escaped = xml_escape(&display);
    format!("<w:p>{p_pr}<w:r>{r_pr}<w:t xml:space=\"preserve\">{escaped}</w:t></w:r></w:p>")
}

/// Generates a native `.docx` Word document, optionally restoring reversible
/// DLP tokens locally via `vault`.
pub fn write_docx(
    output_path: &Path,
    title: &str,
    sections: &[WriteDocxSection],
    vault: &SessionVault,
    unmask: bool,
) -> Result<Value, AppError> {
    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    let mut unmasked_blocks = 0usize;
    let mut resolve_text = |raw: &str| -> String {
        if !unmask {
            return raw.to_string();
        }
        let restored = vault.unmask(raw);
        if restored != raw {
            unmasked_blocks += 1;
        }
        restored
    };

    let mut body = String::new();
    let title_text = resolve_text(title.trim());
    if !title_text.is_empty() {
        body.push_str(&docx_paragraph(&title_text, true, Some(32), false));
    }

    for section in sections {
        if let Some(heading) = section
            .heading
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let resolved = resolve_text(heading);
            body.push_str(&docx_paragraph(&resolved, true, Some(26), false));
        }
        for para in &section.paragraphs {
            let resolved = resolve_text(para);
            body.push_str(&docx_paragraph(&resolved, false, Some(22), false));
        }
        for bullet in &section.bullets {
            let resolved = resolve_text(bullet);
            body.push_str(&docx_paragraph(&resolved, false, Some(22), true));
        }
        if let Some(table) = &section.table {
            body.push_str("<w:tbl><w:tblPr><w:tblBorders><w:top w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/><w:bottom w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/><w:left w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/><w:right w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/><w:insideH w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/><w:insideV w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/></w:tblBorders></w:tblPr>");
            if !table.headers.is_empty() {
                body.push_str("<w:tr>");
                for h in &table.headers {
                    let resolved = resolve_text(h);
                    body.push_str("<w:tc>");
                    body.push_str(&docx_paragraph(&resolved, true, Some(20), false));
                    body.push_str("</w:tc>");
                }
                body.push_str("</w:tr>");
            }
            for row in &table.rows {
                body.push_str("<w:tr>");
                for cell in row {
                    let resolved = resolve_text(cell);
                    body.push_str("<w:tc>");
                    body.push_str(&docx_paragraph(&resolved, false, Some(20), false));
                    body.push_str("</w:tc>");
                }
                body.push_str("</w:tr>");
            }
            body.push_str("</w:tbl>");
        }
    }

    let document_xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
         <w:body>{body}<w:sectPr/></w:body></w:document>"
    );
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
        <Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
        <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-officedocument.relationships+xml\"/>\
        <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
        <Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
        </Types>";
    let rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
        <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
        <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/>\
        </Relationships>";

    let tmp_path = output_path.with_extension("docx.tmp");
    {
        use std::io::Write as _;
        let file = std::fs::File::create(&tmp_path)?;
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("[Content_Types].xml", opts)
            .map_err(|e| AppError::Other(format!("DOCX zip error: {e}")))?;
        zip.write_all(content_types.as_bytes())?;
        zip.start_file("_rels/.rels", opts)
            .map_err(|e| AppError::Other(format!("DOCX zip error: {e}")))?;
        zip.write_all(rels.as_bytes())?;
        zip.start_file("word/document.xml", opts)
            .map_err(|e| AppError::Other(format!("DOCX zip error: {e}")))?;
        zip.write_all(document_xml.as_bytes())?;
        zip.finish()
            .map_err(|e| AppError::Other(format!("DOCX zip finish error: {e}")))?;
    }
    if std::fs::rename(&tmp_path, output_path).is_err() {
        let _ = std::fs::remove_file(output_path);
        std::fs::rename(&tmp_path, output_path)?;
    }

    Ok(json!({
        "outputPath": output_path.display().to_string(),
        "sectionsWritten": sections.len(),
        "unmaskedBlocks": unmasked_blocks,
    }))
}

/// Reads project-shared DLP glossary terms from `<folder>/.g-harness/dlp-glossary.json`
/// inside canonicalized project roots.
pub fn load_project_dlp_glossary(folders: &[String]) -> Vec<(String, String)> {
    let mut terms: Vec<(String, String)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for folder in folders {
        let root = Path::new(folder);
        let candidate = root.join(".g-harness").join("dlp-glossary.json");
        let Some(safe) = crate::security::canonical_within(root, &candidate) else {
            continue;
        };
        let Ok(raw) = std::fs::read_to_string(&safe) else {
            continue;
        };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        if let Some(arr) = val.get("terms").and_then(Value::as_array) {
            for item in arr {
                if let (Some(term), Some(cat)) = (
                    item.get("term").and_then(Value::as_str),
                    item.get("category").and_then(Value::as_str),
                ) {
                    let t = term.trim();
                    let c = cat.trim().to_ascii_uppercase();
                    if !t.is_empty() && !c.is_empty() && seen.insert(t.to_string()) {
                        terms.push((t.to_string(), c));
                    }
                }
            }
        } else if let Some(obj) = val.as_object() {
            for (term, cat) in obj {
                if let Some(cat_str) = cat.as_str() {
                    let t = term.trim();
                    let c = cat_str.trim().to_ascii_uppercase();
                    if !t.is_empty() && !c.is_empty() && seen.insert(t.to_string()) {
                        terms.push((t.to_string(), c));
                    }
                }
            }
        }
    }
    terms
}

/// Batch masks or unmasks UTF-8 text deliverables (`.txt`, `.md`, `.csv`, `.tsv`, `.json`)
/// inside `input_dir` into `output_dir` using `SessionVault`.
pub fn batch_dlp_folder(
    input_dir: &Path,
    output_dir: &Path,
    mode: &str,
    policy: &MaskingPolicy,
    vault: &mut SessionVault,
) -> Result<Value, AppError> {
    if !input_dir.is_dir() {
        return Err(AppError::Other(format!(
            "Source directory does not exist: {}",
            input_dir.display()
        )));
    }
    if mode != "mask" && mode != "unmask" {
        return Err(AppError::Other(format!(
            "Unsupported batch DLP mode: {mode}"
        )));
    }
    let root = std::fs::canonicalize(input_dir)?;
    std::fs::create_dir_all(output_dir)?;

    let mut processed_files = 0usize;
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if name != ".git"
                    && name != ".g-harness"
                    && name != "node_modules"
                    && name != "target"
                    && name != "dist"
                {
                    stack.push(path);
                }
                continue;
            }
            let ext = ext_lower(&path);
            if !matches!(ext.as_str(), "txt" | "md" | "csv" | "tsv" | "json") {
                continue;
            }
            let Ok(content) = std::fs::read_to_string(&path) else {
                continue;
            };
            let rel = path.strip_prefix(&root).unwrap_or(&path);
            let target = output_dir.join(rel);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let transformed = if mode == "mask" {
                if policy.reversible {
                    masking::mask_with_vault::<fn(&str) -> Vec<DetectedSpan>>(
                        &content, policy, vault, None,
                    )
                    .text
                } else {
                    masking::mask_with(&content, policy).text
                }
            } else {
                vault.unmask(&content)
            };
            crate::skills::atomic_write(&target, &transformed)?;
            processed_files += 1;
        }
    }

    Ok(json!({
        "processedFiles": processed_files,
        "mode": mode,
        "outputDir": output_dir.display().to_string(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sensitive_column_headers_detect_russian_and_english_business_entities() {
        assert_eq!(auto_sensitive_category("Клиент"), Some("CLIENT"));
        assert_eq!(auto_sensitive_category("Склад отгрузки"), Some("WAREHOUSE"));
        assert_eq!(auto_sensitive_category("Бренд"), Some("BRAND"));
        assert_eq!(
            auto_sensitive_category("Контактное лицо (ФИО)"),
            Some("PERSON")
        );
        assert_eq!(auto_sensitive_category("Остаток_шт"), None);
        assert_eq!(auto_sensitive_category("Цена_руб"), None);
    }

    #[test]
    fn xlsx_end_to_end_reversible_query_and_formula_output() {
        let tmp = std::env::temp_dir().join(format!("g-harness-office-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).expect("tmp");
        let input_xlsx = tmp.join("stock.xlsx");
        let output_xlsx = tmp.join("report.xlsx");

        // 1. Create a real input workbook with Russian corporate data.
        let empty_vault = SessionVault::from_entries("s1", &[]);
        write_xlsx(
            &input_xlsx,
            &[WriteSheetSpec {
                name: "Остатки".into(),
                headers: vec![
                    "Склад".into(),
                    "Клиент".into(),
                    "Бренд".into(),
                    "Остаток".into(),
                ],
                rows: vec![
                    vec![
                        json!("Уссурийск"),
                        json!("Магнит"),
                        json!("Зена"),
                        json!(120),
                    ],
                    vec![
                        json!("Хабаровск"),
                        json!("Магнит"),
                        json!("Зена"),
                        json!(80),
                    ],
                    vec![
                        json!("Уссурийск"),
                        json!("Пятёрочка"),
                        json!("Ахмад"),
                        json!(50),
                    ],
                ],
            }],
            &empty_vault,
            false,
        )
        .expect("write input xlsx");

        // 2. Inspect with reversible DLP active: real names become placeholders!
        let mut vault = SessionVault::from_entries("s1", &[]);
        let policy = MaskingPolicy {
            reversible: true,
            ..MaskingPolicy::default()
        };
        let inspected = inspect_document(&input_xlsx, None, Some(10), &policy, &mut vault, None)
            .expect("inspect");
        let inspected_json = inspected.to_string();
        assert!(!inspected_json.contains("Магнит"), "{inspected_json}");
        assert!(!inspected_json.contains("Уссурийск"), "{inspected_json}");
        assert!(!inspected_json.contains("Зена"), "{inspected_json}");
        assert!(inspected_json.contains("{{CLIENT_1}}"), "{inspected_json}");
        assert!(
            inspected_json.contains("{{WAREHOUSE_1}}"),
            "{inspected_json}"
        );

        // 3. Cloud LLM filters by {{CLIENT_1}} and aggregates sum(Остаток) by Бренд!
        let queried = query_table(
            &input_xlsx,
            &TableQuery {
                filters: vec![TableFilter {
                    column: "Клиент".into(),
                    op: "eq".into(),
                    value: json!("{{CLIENT_1}}"),
                }],
                group_by: vec!["Бренд".into()],
                aggregations: vec![TableAggregation {
                    column: "Остаток".into(),
                    op: "sum".into(),
                    alias: Some("total_stock".into()),
                }],
                ..TableQuery::default()
            },
            &policy,
            &mut vault,
        )
        .expect("query");
        assert_eq!(queried["matchedRows"], 2);
        assert_eq!(queried["rows"][0][0], "{{BRAND_1}}");
        assert_eq!(queried["rows"][0][1], 200.0);

        // 4. Cloud LLM writes report.xlsx with placeholders & real Excel formula -> restored locally!
        let written = write_xlsx(
            &output_xlsx,
            &[WriteSheetSpec {
                name: "Итог".into(),
                headers: vec!["Клиент".into(), "Бренд".into(), "Итого".into()],
                rows: vec![
                    vec![json!("{{CLIENT_1}}"), json!("{{BRAND_1}}"), json!(200)],
                    vec![json!("Всего"), json!(""), json!("=SUM(C2:C2)")],
                ],
            }],
            &vault,
            true,
        )
        .expect("write report");
        assert!(written["unmaskedCells"].as_u64().unwrap_or(0) >= 2);

        // Verify disk file has real Russian names restored!
        let raw_table = load_table(&output_xlsx, None).expect("reload report");
        assert_eq!(raw_table.rows[0][0], "Магнит");
        assert_eq!(raw_table.rows[0][1], "Зена");

        // 5. Verify unmask_file restores an offline HTML dashboard locally without echoing raw data.
        let html_path = tmp.join("dashboard.html");
        std::fs::write(
            &html_path,
            "<h1>Отчёт для {{CLIENT_1}} ({{WAREHOUSE_1}})</h1>",
        )
        .expect("write html");
        let res = unmask_file(&html_path, &html_path, &vault).expect("unmask html");
        assert_eq!(res["restored"], true);
        let disk_html = std::fs::read_to_string(&html_path).expect("read html");
        assert_eq!(disk_html, "<h1>Отчёт для Магнит (Уссурийск)</h1>");

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn russian_semicolon_csv_with_bom_loads_cleanly() {
        let tmp = std::env::temp_dir().join(format!("g-harness-csv-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).expect("tmp");
        let csv_path = tmp.join("sales.csv");
        std::fs::write(
            &csv_path,
            "\u{feff}Клиент;Сумма\nМагнит;1 540,50\nПятёрочка;2 000,00\n",
        )
        .expect("write csv");

        let table = load_table(&csv_path, None).expect("load csv");
        assert_eq!(table.headers, vec!["Клиент", "Сумма"]);
        assert_eq!(table.rows.len(), 2);
        assert_eq!(parse_number(&table.rows[0][1]), Some(1540.5));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn write_docx_round_trips_and_unmasks_vault_placeholders() {
        let tmp = std::env::temp_dir().join(format!("g-harness-docx-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).expect("tmp");
        let docx_path = tmp.join("memo.docx");

        let vault = SessionVault::from_entries(
            "s1",
            &[crate::models::VaultEntry {
                session_id: "s1".into(),
                token: "{{CLIENT_1}}".into(),
                original: "ООО Альфа".into(),
                category: "CLIENT".into(),
                source: "manual".into(),
                created_at: "2026-12-15T00:00:00Z".into(),
            }],
        );
        let res = write_docx(
            &docx_path,
            "Отчёт для {{CLIENT_1}}",
            &[WriteDocxSection {
                heading: Some("Итоги".into()),
                paragraphs: vec!["Поставка согласована с {{CLIENT_1}}.".into()],
                bullets: vec!["Срок: Q4".into()],
                table: Some(WriteDocxTable {
                    headers: vec!["Клиент".into(), "Статус".into()],
                    rows: vec![vec!["{{CLIENT_1}}".into(), "OK".into()]],
                }),
            }],
            &vault,
            true,
        )
        .expect("write docx");
        assert!(res["unmaskedBlocks"].as_u64().unwrap_or(0) >= 3);

        let extracted = extract_docx_text(&docx_path).expect("extract docx");
        assert!(extracted.contains("Отчёт для ООО Альфа"));
        assert!(extracted.contains("Поставка согласована с ООО Альфа."));
        assert!(extracted.contains("• Срок: Q4"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn pptx_slides_are_extracted_in_numeric_order_and_masked() {
        use std::io::Write as _;
        let tmp = std::env::temp_dir().join(format!("g-harness-pptx-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).expect("tmp");
        let pptx_path = tmp.join("deck.pptx");

        let file = std::fs::File::create(&pptx_path).expect("create pptx");
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("ppt/slides/slide2.xml", opts).unwrap();
        zip.write_all(b"<p:sld xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>Second slide</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>").unwrap();
        zip.start_file("ppt/slides/slide1.xml", opts).unwrap();
        zip.write_all(b"<p:sld xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>Contact ceo@acme.test</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>").unwrap();
        zip.finish().unwrap();

        let mut vault = SessionVault::from_entries("s1", &[]);
        let policy = MaskingPolicy {
            reversible: true,
            ..MaskingPolicy::default()
        };
        let inspected =
            inspect_document(&pptx_path, None, None, &policy, &mut vault, None).expect("inspect");
        let text = inspected["text"].as_str().unwrap();
        assert!(text.find("Slide 1").unwrap() < text.find("Slide 2").unwrap());
        assert!(!text.contains("ceo@acme.test"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn project_dlp_glossary_and_batch_folder_work_hermetically() {
        let tmp = std::env::temp_dir().join(format!("g-harness-glossary-{}", uuid::Uuid::new_v4()));
        let proj = tmp.join("proj");
        let out = tmp.join("out");
        std::fs::create_dir_all(proj.join(".g-harness")).unwrap();
        std::fs::write(
            proj.join(".g-harness").join("dlp-glossary.json"),
            r#"{"terms":[{"term":"СекретПроект","category":"PROJECT"}]}"#,
        )
        .unwrap();
        std::fs::write(proj.join("note.md"), "Email: bob@corp.ru\n").unwrap();

        let terms = load_project_dlp_glossary(&[proj.display().to_string()]);
        assert_eq!(terms, vec![("СекретПроект".into(), "PROJECT".into())]);

        let mut vault = SessionVault::from_entries("s1", &[]);
        let policy = MaskingPolicy {
            reversible: true,
            ..MaskingPolicy::default()
        };
        let masked_res = batch_dlp_folder(&proj, &out, "mask", &policy, &mut vault).unwrap();
        assert_eq!(masked_res["processedFiles"], 1);
        let masked_note = std::fs::read_to_string(out.join("note.md")).unwrap();
        assert!(!masked_note.contains("bob@corp.ru"));

        let restored_dir = tmp.join("restored");
        batch_dlp_folder(&out, &restored_dir, "unmask", &policy, &mut vault).unwrap();
        let restored_note = std::fs::read_to_string(restored_dir.join("note.md")).unwrap();
        assert_eq!(restored_note, "Email: bob@corp.ru\n");

        let _ = std::fs::remove_dir_all(&tmp);
    }
}

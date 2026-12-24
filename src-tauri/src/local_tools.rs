use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::limits;
use crate::masking::{self, DetectedSpan, SessionVault};
use crate::models::{Attachment, ToolResult};
use crate::office_engine;

#[derive(Debug, Clone)]
pub struct LocalFileAnalysis {
    pub path: String,
    pub name: String,
    pub kind: String,
    pub result: ToolResult,
    pub summary: String,
    pub masked: usize,
}

const MAX_ROWS: usize = 200;
const MAX_SCAN_FILES: usize = 200;

pub fn analyze_candidates_with_vault(
    folders: &[String],
    prompt: &str,
    attachments: &[Attachment],
    policy: &masking::MaskingPolicy,
    vault: &mut SessionVault,
    config_dir: Option<&Path>,
) -> Vec<LocalFileAnalysis> {
    let mut paths: Vec<PathBuf> = Vec::new();
    for attachment in attachments {
        let path = PathBuf::from(&attachment.path);
        if supported(&path) {
            paths.push(path);
        }
    }

    let mut candidates = Vec::new();
    for folder in folders {
        collect_files(Path::new(folder), 0, &mut candidates);
        if candidates.len() >= MAX_SCAN_FILES {
            break;
        }
    }

    let lower = prompt.to_lowercase();
    let mut mentioned = false;
    for path in candidates {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if !name.is_empty() && lower.contains(&name) {
            mentioned = true;
            if !paths.iter().any(|existing| existing == &path) {
                paths.push(path);
            }
        }
    }

    if !mentioned && attachments.is_empty() {
        let wants_file = [
            "\u{0444}\u{0430}\u{0439}\u{043b}",                 // file
            "\u{0432}\u{044b}\u{0433}\u{0440}\u{0443}\u{0437}", // upload/export
            "csv",
            "tsv",
            "xlsx",
            "xls",
            "ods",
            "pdf",
            "docx",
            "json",
            "sql",
            "markdown",
            "md",
        ]
        .iter()
        .any(|needle| lower.contains(needle));
        if wants_file {
            if let Some(path) = candidates_newest(folders) {
                if supported(&path) {
                    paths.push(path);
                }
            }
        }
    }

    paths.truncate(3);
    paths
        .into_iter()
        .filter_map(|path| {
            analyze_path_with_vault(&path, policy, vault, config_dir)
                .ok()
                .flatten()
        })
        .collect()
}

fn candidates_newest(folders: &[String]) -> Option<PathBuf> {
    let mut files = Vec::new();
    for folder in folders {
        collect_files(Path::new(folder), 0, &mut files);
    }
    files
        .into_iter()
        .filter(|path| supported(path))
        .max_by_key(|path| {
            std::fs::metadata(path)
                .and_then(|metadata| metadata.modified())
                .ok()
        })
}

fn collect_files(dir: &Path, depth: usize, result: &mut Vec<PathBuf>) {
    if depth > 3 || result.len() >= MAX_SCAN_FILES {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if path.is_dir() {
            if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
                if name.starts_with('.') || name == "node_modules" || name == "target" {
                    continue;
                }
            }
            collect_files(&path, depth + 1, result);
        } else if supported(&path) {
            result.push(path);
        }
        if result.len() >= MAX_SCAN_FILES {
            return;
        }
    }
}

pub fn supported(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|extension| extension.to_str())
            .map(str::to_lowercase)
            .as_deref(),
        Some("csv")
            | Some("tsv")
            | Some("xlsx")
            | Some("xls")
            | Some("xlsm")
            | Some("xlsb")
            | Some("ods")
            | Some("pdf")
            | Some("docx")
            | Some("json")
            | Some("sql")
            | Some("md")
            | Some("txt")
    )
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn analyze_path(
    path: &Path,
    policy: &masking::MaskingPolicy,
) -> Result<Option<LocalFileAnalysis>, String> {
    let mut vault = SessionVault::default();
    analyze_path_with_vault(path, policy, &mut vault, None)
}

pub fn analyze_path_with_vault(
    path: &Path,
    policy: &masking::MaskingPolicy,
    vault: &mut SessionVault,
    config_dir: Option<&Path>,
) -> Result<Option<LocalFileAnalysis>, String> {
    let metadata = std::fs::metadata(path).map_err(|error| error.to_string())?;
    if metadata.len() > limits::MAX_FILE_BYTES {
        return Err(format!(
            "File exceeds the {} byte limit",
            limits::MAX_FILE_BYTES
        ));
    }

    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_lowercase();
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| path.display().to_string());

    let (result, summary, masked) = match extension.as_str() {
        "xlsx" | "xls" | "xlsm" | "xlsb" | "ods" | "csv" | "tsv" => {
            analyze_tabular_office(path, &extension, policy, vault).map_err(|e| e.to_string())?
        }
        "pdf" | "docx" => analyze_rich_document(path, &extension, policy, vault, config_dir)
            .map_err(|e| e.to_string())?,
        "json" => {
            analyze_json(path, policy, vault, config_dir).map_err(|error| error.to_string())?
        }
        _ => analyze_text(path, policy, vault, config_dir).map_err(|error| error.to_string())?,
    };

    Ok(Some(LocalFileAnalysis {
        path: path.display().to_string(),
        name,
        kind: extension,
        result,
        summary,
        masked,
    }))
}

fn analyze_tabular_office(
    path: &Path,
    extension: &str,
    policy: &masking::MaskingPolicy,
    vault: &mut SessionVault,
) -> Result<(ToolResult, String, usize), crate::error::AppError> {
    let table = office_engine::load_table(path, None)?;
    let row_count = table.rows.len();
    let mut masked = 0usize;
    let mut rows = Vec::with_capacity(row_count.min(MAX_ROWS));

    for row in table.rows.iter().take(MAX_ROWS) {
        let mut out_row = Vec::with_capacity(table.headers.len());
        for (idx, value) in row.iter().enumerate() {
            if policy.reversible {
                if let Some(cat) = table
                    .headers
                    .get(idx)
                    .and_then(|h| office_engine::auto_sensitive_category(h))
                {
                    if !value.trim().is_empty() {
                        let tok = vault.token_for(value.trim(), cat, "table");
                        masked += 1;
                        out_row.push(Value::String(tok));
                        continue;
                    }
                }
                let outcome = masking::mask_with_vault::<fn(&str) -> Vec<DetectedSpan>>(
                    value, policy, vault, None,
                );
                masked += outcome.count;
                out_row.push(Value::String(outcome.text));
            } else {
                let outcome = masking::mask_with(value, policy);
                masked += outcome.count;
                out_row.push(Value::String(outcome.text));
            }
        }
        rows.push(out_row);
    }

    let summary = format!(
        "{} · {} rows · {} columns",
        extension.to_uppercase(),
        row_count,
        table.headers.len()
    );
    Ok((
        ToolResult {
            kind: "table".into(),
            columns: table.headers,
            rows,
            row_count,
            text: None,
        },
        summary,
        masked,
    ))
}

fn analyze_rich_document(
    path: &Path,
    extension: &str,
    policy: &masking::MaskingPolicy,
    vault: &mut SessionVault,
    config_dir: Option<&Path>,
) -> Result<(ToolResult, String, usize), crate::error::AppError> {
    let inspected = office_engine::inspect_document(path, None, None, policy, vault, config_dir)?;
    let text = inspected
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let chars = inspected
        .get("totalChars")
        .and_then(Value::as_u64)
        .unwrap_or(text.chars().count() as u64);
    let summary = format!("{} · {} chars", extension.to_uppercase(), chars);
    Ok((
        ToolResult {
            kind: "text".into(),
            columns: Vec::new(),
            rows: Vec::new(),
            row_count: 0,
            text: Some(text),
        },
        summary,
        0,
    ))
}

fn mask_text_local(
    input: &str,
    policy: &masking::MaskingPolicy,
    vault: &mut SessionVault,
    config_dir: Option<&Path>,
) -> masking::MaskOutcome {
    if policy.reversible {
        let profile = match config_dir {
            Some(cfg) => crate::dlp_packs::compile_for_context(cfg, &policy.enabled_packs, &[]),
            None => crate::dlp_packs::compile_for_enabled_ids(&policy.enabled_packs),
        };
        masking::mask_with_vault_profile::<fn(&str) -> Vec<DetectedSpan>>(
            input, policy, vault, &profile, None,
        )
    } else {
        masking::mask_with(input, policy)
    }
}

fn analyze_json(
    path: &Path,
    policy: &masking::MaskingPolicy,
    vault: &mut SessionVault,
    config_dir: Option<&Path>,
) -> Result<(ToolResult, String, usize), Box<dyn std::error::Error>> {
    let text = std::fs::read_to_string(path)?;
    let value: Value = serde_json::from_str(&text)?;
    if let Some(table) = table_from_json(&value) {
        let (table, masked) = mask_table(table, policy, vault, config_dir);
        let summary = format!(
            "JSON · {} rows · {} columns",
            table.row_count,
            table.columns.len()
        );
        return Ok((table, summary, masked));
    }
    let masked = mask_text_local(&text, policy, vault, config_dir);
    let preview = masked.text.chars().take(3000).collect::<String>();
    Ok((
        ToolResult {
            kind: "text".into(),
            columns: Vec::new(),
            rows: Vec::new(),
            row_count: 0,
            text: Some(preview),
        },
        "JSON · nested structure".into(),
        masked.count,
    ))
}

fn analyze_text(
    path: &Path,
    policy: &masking::MaskingPolicy,
    vault: &mut SessionVault,
    config_dir: Option<&Path>,
) -> Result<(ToolResult, String, usize), Box<dyn std::error::Error>> {
    let text = std::fs::read_to_string(path)?;
    let masked = mask_text_local(&text, policy, vault, config_dir);
    let lines = text.lines().count();
    let statements = text.matches(';').count();
    let summary = if path.extension().and_then(|ext| ext.to_str()) == Some("sql") {
        format!("SQL · {} lines · {} statements", lines, statements)
    } else {
        format!("Text · {} lines", lines)
    };
    Ok((
        ToolResult {
            kind: "table".into(),
            columns: vec!["Metric".into(), "Value".into()],
            rows: vec![
                vec![
                    Value::String("Lines".into()),
                    Value::Number((lines as u64).into()),
                ],
                vec![
                    Value::String("Characters".into()),
                    Value::Number((text.chars().count() as u64).into()),
                ],
                vec![
                    Value::String("Fragment".into()),
                    Value::String(masked.text.chars().take(1200).collect::<String>()),
                ],
            ],
            row_count: 3,
            text: None,
        },
        summary,
        masked.count,
    ))
}

fn table_from_json(value: &Value) -> Option<ToolResult> {
    if let Some(object) = value.as_object() {
        let columns = object.get("columns").and_then(Value::as_array);
        let rows = object.get("rows").and_then(Value::as_array);
        if let (Some(columns), Some(rows)) = (columns, rows) {
            let columns: Vec<String> = columns
                .iter()
                .map(|column| match column {
                    Value::String(name) => name.clone(),
                    other => other.to_string(),
                })
                .collect();
            let rows: Vec<Vec<Value>> = rows
                .iter()
                .filter_map(|row| row.as_array().cloned())
                .take(MAX_ROWS)
                .collect();
            let row_count = rows.len();
            return Some(ToolResult {
                kind: "table".into(),
                columns,
                rows,
                row_count,
                text: None,
            });
        }
    }

    if let Some(array) = value.as_array() {
        if !array.is_empty() && array.iter().all(|item| item.is_object()) {
            let mut columns: Vec<String> = Vec::new();
            for item in array {
                if let Some(object) = item.as_object() {
                    for key in object.keys() {
                        if !columns.contains(key) {
                            columns.push(key.clone());
                        }
                    }
                }
            }
            let rows: Vec<Vec<Value>> = array
                .iter()
                .take(MAX_ROWS)
                .map(|item| {
                    columns
                        .iter()
                        .map(|column| item.get(column).cloned().unwrap_or(Value::Null))
                        .collect()
                })
                .collect();
            let row_count = rows.len();
            return Some(ToolResult {
                kind: "table".into(),
                columns,
                rows,
                row_count,
                text: None,
            });
        }
    }
    None
}

fn mask_table(
    mut table: ToolResult,
    policy: &masking::MaskingPolicy,
    vault: &mut SessionVault,
    config_dir: Option<&Path>,
) -> (ToolResult, usize) {
    let mut masked = 0;
    for row in &mut table.rows {
        for cell in row {
            if let Value::String(text) = cell {
                let outcome = mask_text_local(text, policy, vault, config_dir);
                masked += outcome.count;
                *text = outcome.text;
            }
        }
    }
    (table, masked)
}

pub fn analysis_prompt_suffix(analyses: &[LocalFileAnalysis]) -> String {
    if analyses.is_empty() {
        return String::new();
    }
    let mut text = String::from("\n\n## Local project file analysis\n");
    for analysis in analyses {
        text.push_str(&format!(
            "\n### {} ({})\n{}\n",
            analysis.name, analysis.path, analysis.summary
        ));
        if analysis.result.kind == "table" {
            text.push_str(&format!(
                "Columns: {}\n",
                analysis.result.columns.join(", ")
            ));
            for row in analysis.result.rows.iter().take(10) {
                let cells: Vec<String> = row
                    .iter()
                    .map(|cell| {
                        cell.as_str()
                            .map(str::to_string)
                            .unwrap_or_else(|| cell.to_string())
                    })
                    .collect();
                text.push_str(&format!("- {}\n", cells.join(" | ")));
            }
        } else if let Some(preview) = &analysis.result.text {
            text.push_str(preview);
            text.push('\n');
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_supported_extensions() {
        assert!(supported(Path::new("a.csv")));
        assert!(supported(Path::new("a.SQL")));
        assert!(supported(Path::new("a.xlsx")));
        assert!(supported(Path::new("a.pdf")));
        assert!(supported(Path::new("a.docx")));
        assert!(!supported(Path::new("a.exe")));
        assert!(!supported(Path::new("a.png")));
    }

    #[test]
    fn csv_analysis_produces_table() {
        let path = std::env::temp_dir().join(format!("g-harness-{}.csv", uuid::Uuid::new_v4()));
        std::fs::write(&path, "store,revenue\nA,100\nB,200\n").unwrap();
        let analysis = analyze_path(&path, &masking::MaskingPolicy::default())
            .unwrap()
            .unwrap();
        assert_eq!(analysis.result.kind, "table");
        assert_eq!(analysis.result.columns, vec!["store", "revenue"]);
        assert_eq!(analysis.result.row_count, 2);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn json_and_text_analysis_use_reversible_session_vault_when_enabled() {
        let dir = std::env::temp_dir().join(format!("g-harness-lt-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let json_path = dir.join("contacts.json");
        std::fs::write(&json_path, r#"{"owner":"alice@corp.example"}"#).unwrap();
        let txt_path = dir.join("notes.txt");
        std::fs::write(&txt_path, "Contact alice@corp.example for details\n").unwrap();

        let policy = masking::MaskingPolicy {
            reversible: true,
            ..masking::MaskingPolicy::default()
        };
        let mut vault = SessionVault::from_entries("sess-lt", &[]);
        let json_res = analyze_path_with_vault(&json_path, &policy, &mut vault, None)
            .unwrap()
            .unwrap();
        let txt_res = analyze_path_with_vault(&txt_path, &policy, &mut vault, None)
            .unwrap()
            .unwrap();

        assert!(json_res
            .result
            .text
            .as_deref()
            .unwrap()
            .contains("{{EMAIL_1}}"));
        assert_eq!(
            txt_res.result.rows[2][1].as_str().unwrap(),
            "Contact {{EMAIL_1}} for details\n"
        );
        assert_eq!(vault.take_new_entries().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

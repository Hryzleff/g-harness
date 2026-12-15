//! Native Rust office & tabular document MCP server.
//!
//! Spawned by `pi` as `g-harness --mcp-office`.
//! Speaks newline-delimited JSON-RPC over stdio (MCP stdio transport), enforces
//! the live `sandbox.json` path allowlists/denylists on every tool call, and
//! integrates directly with the session's reversible SQLite DLP Vault.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::{json, Value};

use crate::db::Db;
use crate::error::AppError;
use crate::masking::SessionVault;
use crate::office_engine::{self, TableQuery, WriteDocxSection, WriteSheetSpec};

const PROTOCOL_VERSION: &str = "2024-11-05";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LiveSandbox {
    execution_mode: String,
    write_roots: Vec<String>,
    read_roots: Vec<String>,
    allowed_files: Vec<String>,
    deny_roots: Vec<String>,
    #[serde(default)]
    session_id: String,
    #[serde(default)]
    project_id: Option<String>,
}

pub fn run() {
    let db_path = match std::env::var("G_HARNESS_DB") {
        Ok(path) if !path.trim().is_empty() => PathBuf::from(path),
        _ => {
            eprintln!("[harness-office] G_HARNESS_DB is not set");
            std::process::exit(2);
        }
    };
    let sandbox_file = match std::env::var("G_HARNESS_SANDBOX_FILE") {
        Ok(path) if !path.trim().is_empty() => PathBuf::from(path),
        _ => {
            eprintln!("[harness-office] G_HARNESS_SANDBOX_FILE is not set");
            std::process::exit(2);
        }
    };
    let config_dir = std::env::var("G_HARNESS_CONFIG_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| db_path.parent().map(Path::to_path_buf));

    let db = match Db::open_worker(&db_path) {
        Ok(db) => db,
        Err(error) => {
            eprintln!(
                "[harness-office] could not open {}: {error}",
                db_path.display()
            );
            std::process::exit(2);
        }
    };

    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in BufReader::new(stdin.lock()).lines() {
        let Ok(line) = line else { break };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(request) = serde_json::from_str::<Value>(trimmed) else {
            let _ = write_response(
                &mut stdout,
                json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": "Could not parse JSON-RPC" }
                }),
            );
            continue;
        };

        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let method = request
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default();

        let response = match method {
            "initialize" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "harness-office", "version": env!("CARGO_PKG_VERSION") }
                }
            })),
            "notifications/initialized" | "initialized" => None,
            "ping" => Some(json!({ "jsonrpc": "2.0", "id": id, "result": {} })),
            "tools/list" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "tools": tool_schemas() }
            })),
            "tools/call" => Some(handle_call(
                &db,
                &sandbox_file,
                config_dir.as_deref(),
                &id,
                request.get("params"),
            )),
            _ => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("Unknown method: {method}") }
            })),
        };

        if let Some(response) = response {
            if write_response(&mut stdout, response).is_err() {
                break;
            }
        }
    }
}

fn write_response(stdout: &mut std::io::Stdout, value: Value) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(&value)?;
    line.push(b'\n');
    stdout.write_all(&line)?;
    stdout.flush()
}

fn tool_schemas() -> Vec<Value> {
    vec![
        json!({
            "name": "inspect_document",
            "description": "Inspect a local .xlsx, .xls, .ods, .csv, .tsv, .pdf, or .docx file natively (no Python required). For spreadsheets/CSV returns sheets, row/column counts, column types, DLP-protected columns, and masked sample rows. For PDF/DOCX returns masked text and tables.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Path to the file inside project folders or attachments" },
                    "sheet": { "type": "string", "description": "Optional worksheet name for Excel/ODS files (defaults to first sheet)" },
                    "sampleRows": { "type": "integer", "description": "Sample rows to return (default 15, max 50)" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "query_table",
            "description": "Run fast local filtering, grouping, aggregations (sum/avg/min/max/count/count_distinct), and sorting on .xlsx/.xls/.ods/.csv/.tsv files (handles 500k+ rows natively without Python). Automatically masks sensitive columns into reversible placeholders like {{CLIENT_1}} and accepts those placeholders inside filters.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Path to the spreadsheet or CSV/TSV file" },
                    "sheet": { "type": "string", "description": "Optional worksheet name" },
                    "filters": {
                        "type": "array",
                        "description": "Optional filter predicates; placeholder values like {{CLIENT_1}} are matched locally",
                        "items": {
                            "type": "object",
                            "properties": {
                                "column": { "type": "string" },
                                "op": { "type": "string", "enum": ["eq", "neq", "contains", "gt", "gte", "lt", "lte"] },
                                "value": {}
                            },
                            "required": ["column", "op", "value"]
                        }
                    },
                    "groupBy": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Columns to group by"
                    },
                    "aggregations": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "column": { "type": "string" },
                                "op": { "type": "string", "enum": ["sum", "avg", "min", "max", "count", "count_distinct"] },
                                "alias": { "type": "string" }
                            },
                            "required": ["column", "op"]
                        }
                    },
                    "select": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Columns to return when not grouping"
                    },
                    "sortBy": { "type": "string", "description": "Column or aggregation alias to sort by" },
                    "sortDesc": { "type": "boolean", "description": "Sort descending when true" },
                    "limit": { "type": "integer", "description": "Max rows to return (default 50, max 200)" },
                    "maskColumns": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Additional column names to mask into reversible placeholders"
                    }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "write_xlsx",
            "description": "Create a native .xlsx Excel workbook with bold headers, autofitted columns, real Excel formulas (any string starting with '=' like '=SUM(B2:B10)'), and automatic local restoration of reversible DLP placeholders ({{CLIENT_1}} -> real value on disk).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "outputPath": { "type": "string", "description": "Destination .xlsx path inside writable project/workspace roots" },
                    "sheets": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "name": { "type": "string" },
                                "headers": { "type": "array", "items": { "type": "string" } },
                                "rows": { "type": "array", "items": { "type": "array" } }
                            },
                            "required": ["name", "rows"]
                        }
                    }
                },
                "required": ["outputPath", "sheets"]
            }
        }),
        json!({
            "name": "write_docx",
            "description": "Create a native .docx Word document with title, headings, paragraphs, bullet lists, tables, and automatic local restoration of reversible DLP placeholders ({{CLIENT_1}} -> real value on disk).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "outputPath": { "type": "string", "description": "Destination .docx path inside writable project/workspace roots" },
                    "title": { "type": "string", "description": "Document title" },
                    "sections": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "heading": { "type": "string" },
                                "paragraphs": { "type": "array", "items": { "type": "string" } },
                                "bullets": { "type": "array", "items": { "type": "string" } },
                                "table": {
                                    "type": "object",
                                    "properties": {
                                        "headers": { "type": "array", "items": { "type": "string" } },
                                        "rows": { "type": "array", "items": { "type": "array", "items": { "type": "string" } } }
                                    }
                                }
                            }
                        }
                    }
                },
                "required": ["outputPath", "title", "sections"]
            }
        }),
        json!({
            "name": "unmask_file",
            "description": "Restore reversible DLP placeholders ({{CLIENT_1}}, {{PERSON_1}}, ...) inside a locally created text deliverable (.html dashboard, .md, .csv, .txt, .json) without exposing the real values to the cloud model.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "inputPath": { "type": "string", "description": "Path to the file containing placeholders" },
                    "outputPath": { "type": "string", "description": "Optional output path (defaults to overwriting inputPath)" }
                },
                "required": ["inputPath"]
            }
        }),
    ]
}

fn read_sandbox(sandbox_file: &Path) -> Result<LiveSandbox, AppError> {
    let raw = std::fs::read_to_string(sandbox_file).map_err(|e| {
        AppError::Other(format!(
            "Sandbox unavailable ({}): {e}",
            sandbox_file.display()
        ))
    })?;
    serde_json::from_str(&raw).map_err(|e| AppError::Other(format!("Malformed sandbox.json: {e}")))
}

fn strip_long_prefix(path: PathBuf) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path
    }
}

fn canonical_target(raw: &str) -> Result<PathBuf, AppError> {
    let input = PathBuf::from(raw);
    let abs = if input.is_absolute() {
        input
    } else {
        std::env::current_dir()?.join(input)
    };
    if abs.exists() {
        return Ok(strip_long_prefix(std::fs::canonicalize(&abs)?));
    }
    // For new output files, canonicalize the nearest existing ancestor.
    let mut tail = Vec::new();
    let mut cur = abs.clone();
    while !cur.exists() {
        let Some(name) = cur.file_name() else {
            break;
        };
        tail.push(name.to_os_string());
        let Some(parent) = cur.parent() else {
            break;
        };
        cur = parent.to_path_buf();
    }
    let mut base = if cur.exists() {
        strip_long_prefix(std::fs::canonicalize(&cur)?)
    } else {
        strip_long_prefix(cur)
    };
    for part in tail.into_iter().rev() {
        base.push(part);
    }
    Ok(base)
}

fn path_key(path: &Path) -> String {
    let s = strip_long_prefix(path.to_path_buf())
        .to_string_lossy()
        .to_string();
    if cfg!(windows) {
        s.to_lowercase()
    } else {
        s
    }
}

fn within(root: &str, target: &Path) -> bool {
    let root_path = canonical_target(root).unwrap_or_else(|_| PathBuf::from(root));
    let rk = path_key(&root_path);
    let tk = path_key(target);
    if tk == rk {
        return true;
    }
    let sep = std::path::MAIN_SEPARATOR;
    let prefix = if rk.ends_with(sep) {
        rk
    } else {
        format!("{rk}{sep}")
    };
    tk.starts_with(&prefix)
}

fn check_sandbox_path(
    raw: &str,
    sandbox: &LiveSandbox,
    writable: bool,
) -> Result<PathBuf, AppError> {
    let target = canonical_target(raw)?;
    if sandbox.deny_roots.iter().any(|root| within(root, &target)) {
        return Err(AppError::Other(format!(
            "Sandbox denies runtime path: {raw}"
        )));
    }
    if writable {
        if sandbox.execution_mode == "readonly" {
            return Err(AppError::Other(
                "Readonly mode blocks writing office deliverables".into(),
            ));
        }
        if !sandbox.write_roots.iter().any(|root| within(root, &target)) {
            return Err(AppError::Other(format!(
                "Sandbox denies write outside project/workspace: {raw}"
            )));
        }
    } else {
        let tk = path_key(&target);
        let allowed = sandbox.allowed_files.iter().any(|f| {
            canonical_target(f)
                .map(|p| path_key(&p) == tk)
                .unwrap_or(false)
        });
        if !allowed && !sandbox.read_roots.iter().any(|root| within(root, &target)) {
            return Err(AppError::Other(format!(
                "Sandbox denies read outside project/workspace: {raw}"
            )));
        }
    }
    Ok(target)
}

fn tool_ok(id: &Value, payload: Value) -> Value {
    let text = serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string());
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {
            "content": [{ "type": "text", "text": text }]
        }
    })
}

fn tool_err(id: &Value, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {
            "isError": true,
            "content": [{ "type": "text", "text": message }]
        }
    })
}

fn handle_call(
    db: &Db,
    sandbox_file: &Path,
    config_dir: Option<&Path>,
    id: &Value,
    params: Option<&Value>,
) -> Value {
    let Some(params) = params else {
        return json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32602, "message": "Missing params" }
        });
    };
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));

    let result = dispatch(db, sandbox_file, config_dir, name, &args);
    match result {
        Ok(payload) => tool_ok(id, payload),
        Err(err) => tool_err(id, &err.to_string()),
    }
}

fn dispatch(
    db: &Db,
    sandbox_file: &Path,
    config_dir: Option<&Path>,
    name: &str,
    args: &Value,
) -> Result<Value, AppError> {
    let sandbox = read_sandbox(sandbox_file)?;
    let policy = db.project_masking(sandbox.project_id.as_deref())?;
    let existing = if sandbox.session_id.is_empty() {
        Vec::new()
    } else {
        db.list_session_vault(&sandbox.session_id)?
    };
    let mut vault = SessionVault::from_entries(&sandbox.session_id, &existing);

    let payload = match name {
        "inspect_document" => {
            let raw_path = args
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::Other("Missing required argument: path".into()))?;
            let path = check_sandbox_path(raw_path, &sandbox, false)?;
            let sheet = args.get("sheet").and_then(Value::as_str);
            let sample_rows = args
                .get("sampleRows")
                .and_then(Value::as_u64)
                .map(|n| n as usize);
            office_engine::inspect_document(
                &path,
                sheet,
                sample_rows,
                &policy,
                &mut vault,
                config_dir,
            )?
        }
        "query_table" => {
            let raw_path = args
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::Other("Missing required argument: path".into()))?;
            let path = check_sandbox_path(raw_path, &sandbox, false)?;
            let query: TableQuery = serde_json::from_value(args.clone())
                .map_err(|e| AppError::Other(format!("Invalid query_table arguments: {e}")))?;
            office_engine::query_table(&path, &query, &policy, &mut vault)?
        }
        "write_xlsx" => {
            let raw_out = args
                .get("outputPath")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::Other("Missing required argument: outputPath".into()))?;
            let out_path = check_sandbox_path(raw_out, &sandbox, true)?;
            let sheets: Vec<WriteSheetSpec> =
                serde_json::from_value(args.get("sheets").cloned().unwrap_or_else(|| json!([])))
                    .map_err(|e| AppError::Other(format!("Invalid sheets specification: {e}")))?;
            office_engine::write_xlsx(&out_path, &sheets, &vault, policy.reversible)?
        }
        "write_docx" => {
            let raw_out = args
                .get("outputPath")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::Other("Missing required argument: outputPath".into()))?;
            let out_path = check_sandbox_path(raw_out, &sandbox, true)?;
            let title = args
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let sections: Vec<WriteDocxSection> =
                serde_json::from_value(args.get("sections").cloned().unwrap_or_else(|| json!([])))
                    .map_err(|e| AppError::Other(format!("Invalid sections specification: {e}")))?;
            office_engine::write_docx(&out_path, title, &sections, &vault, policy.reversible)?
        }
        "unmask_file" => {
            let raw_in = args
                .get("inputPath")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::Other("Missing required argument: inputPath".into()))?;
            let raw_out = args
                .get("outputPath")
                .and_then(Value::as_str)
                .unwrap_or(raw_in);
            let in_path = check_sandbox_path(raw_in, &sandbox, false)?;
            let out_path = check_sandbox_path(raw_out, &sandbox, true)?;
            office_engine::unmask_file(&in_path, &out_path, &vault)?
        }
        other => {
            return Err(AppError::Other(format!("Unknown office tool: {other}")));
        }
    };

    if !sandbox.session_id.is_empty() {
        let created = vault.take_new_entries();
        if !created.is_empty() {
            db.insert_vault_entries(&created)?;
        }
    }

    Ok(payload)
}

//! Native Rust office & tabular document MCP server.
//!
//! Spawned by `pi` as `g-harness --mcp-office`.
//! Speaks newline-delimited JSON-RPC over stdio (MCP stdio transport), enforces
//! the live `sandbox.json` path allowlists/denylists on every tool call, and
//! integrates directly with the session's reversible SQLite DLP Vault.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::db::Db;
use crate::error::AppError;
use crate::masking::SessionVault;
use crate::office_engine::{self, TableQuery, WriteDocxSection, WriteSheetSpec};
use crate::sandbox::SandboxPaths;

const PROTOCOL_VERSION: &str = "2024-11-05";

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

pub(crate) fn tool_schemas() -> Vec<Value> {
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
    let sandbox = SandboxPaths::read_file(sandbox_file)?;
    dispatch_with_sandbox(db, &sandbox, config_dir, name, args)
}

pub(crate) fn dispatch_with_sandbox(
    db: &Db,
    sandbox: &SandboxPaths,
    config_dir: Option<&Path>,
    name: &str,
    args: &Value,
) -> Result<Value, AppError> {
    sandbox.check_tool_allowed(name)?;
    let policy = db.project_masking(sandbox.project_id.as_deref())?;
    let project_folders = sandbox
        .project_id
        .as_deref()
        .and_then(|pid| db.project(pid).ok())
        .map(|p| p.folders)
        .unwrap_or_default();
    let profile = match config_dir {
        Some(cfg) => {
            crate::dlp_packs::compile_for_context(cfg, &policy.enabled_packs, &project_folders)
        }
        None => crate::dlp_packs::compile_for_enabled_ids(&policy.enabled_packs),
    };
    let existing = if sandbox.session_id.is_empty() {
        Vec::new()
    } else {
        db.list_session_vault(&sandbox.session_id)?
    };
    let mut vault =
        SessionVault::with_clustering(&sandbox.session_id, &existing, profile.clustering.clone());

    let payload = match name {
        "inspect_document" => {
            let raw_path = args
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::Other("Missing required argument: path".into()))?;
            let path = sandbox.check_path(raw_path, false)?;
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
            let path = sandbox.check_path(raw_path, false)?;
            let query: TableQuery = serde_json::from_value(args.clone())
                .map_err(|e| AppError::Other(format!("Invalid query_table arguments: {e}")))?;
            office_engine::query_table(&path, &query, &policy, &mut vault)?
        }
        "write_xlsx" => {
            let raw_out = args
                .get("outputPath")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::Other("Missing required argument: outputPath".into()))?;
            let out_path = sandbox.check_path(raw_out, true)?;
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
            let out_path = sandbox.check_path(raw_out, true)?;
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
            let in_path = sandbox.check_path(raw_in, false)?;
            let out_path = sandbox.check_path(raw_out, true)?;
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
        let updated = vault.take_updated_entries();
        if !updated.is_empty() {
            db.upsert_vault_entries(&updated)?;
        }
    }

    Ok(payload)
}

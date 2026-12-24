//! Unified Local Inbound MCP Gateway (`g-harness --mcp-gateway`).
//!
//! Exposes G Harness's TrustPlane (live `SandboxPaths` v2 containment,
//! `tool_allowlist`, `expires_at` TTL, ACL-scoped FTS5 session memory,
//! native Office engine, and DLP-masked workspace inspection backed by the
//! reversible `SessionVault`) over one authenticated stdio JSON-RPC 2.0 server
//! so external harnesses (Claude Code, Codex CLI, IDE agents, CI scripts) can
//! call INTO G Harness without bypassing DLP or sandbox boundaries.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};

use crate::db::Db;
use crate::error::AppError;
use crate::masking::{self, DetectedSpan, SessionVault};
use crate::memory_mcp::{self, MemoryScope};
use crate::office_mcp;
use crate::sandbox::SandboxPaths;

const PROTOCOL_VERSION: &str = "2024-11-05";
const MAX_READ_BYTES: usize = 256 * 1024;
const MAX_LIST_ENTRIES: usize = 200;

const OFFICE_WRITE_TOOLS: &[&str] = &["write_xlsx", "write_docx", "unmask_file"];
const OFFICE_ALL_TOOLS: &[&str] = &[
    "inspect_document",
    "query_table",
    "write_xlsx",
    "write_docx",
    "unmask_file",
];

pub fn run() {
    let db_path = match std::env::var("G_HARNESS_DB") {
        Ok(path) if !path.trim().is_empty() => PathBuf::from(path),
        _ => {
            eprintln!("[harness-gateway] G_HARNESS_DB is not set");
            std::process::exit(2);
        }
    };
    let sandbox_file = match std::env::var("G_HARNESS_SANDBOX_FILE") {
        Ok(path) if !path.trim().is_empty() => PathBuf::from(path),
        _ => {
            eprintln!("[harness-gateway] G_HARNESS_SANDBOX_FILE is not set");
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
                "[harness-gateway] could not open {}: {error}",
                db_path.display()
            );
            std::process::exit(2);
        }
    };
    let ro_conn = match Connection::open_with_flags(
        &db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) {
        Ok(conn) => conn,
        Err(error) => {
            eprintln!(
                "[harness-gateway] could not open read-only connection to {}: {error}",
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
        if let Some(response) = handle_request(
            &db,
            &ro_conn,
            &sandbox_file,
            config_dir.as_deref(),
            &request,
        ) {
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

pub(crate) fn handle_request(
    db: &Db,
    ro_conn: &Connection,
    sandbox_file: &Path,
    config_dir: Option<&Path>,
    request: &Value,
) -> Option<Value> {
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let method = request
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default();

    match method {
        "initialize" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": { "tools": {} },
                "serverInfo": {
                    "name": "harness-gateway",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }
        })),
        "notifications/initialized" | "initialized" => None,
        "ping" => Some(json!({ "jsonrpc": "2.0", "id": id, "result": {} })),
        "tools/list" => Some(handle_tools_list(sandbox_file, &id)),
        "tools/call" => Some(handle_tools_call(
            db,
            ro_conn,
            sandbox_file,
            config_dir,
            &id,
            request.get("params"),
        )),
        _ => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("Unknown method: {method}") }
        })),
    }
}

fn all_gateway_tools() -> Vec<Value> {
    let mut tools = vec![
        json!({
            "name": "read_file",
            "description": "Read a UTF-8 file inside sandbox readRoots/allowedFiles with automatic G Harness DLP pack and reversible SessionVault masking ({{CATEGORY_N}}).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Absolute or workspace-relative file path" },
                    "maxBytes": { "type": "integer", "description": "Maximum bytes to read (default 262144)" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "list_files",
            "description": "List entries inside a sandboxed directory under readRoots while skipping denied runtime paths.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Directory path inside sandbox readRoots" },
                    "limit": { "type": "integer", "description": "Maximum entries to return (default 200)" }
                },
                "required": ["path"]
            }
        }),
        memory_mcp::tool_schema(),
    ];
    tools.extend(office_mcp::tool_schemas());
    tools
}

fn handle_tools_list(sandbox_file: &Path, id: &Value) -> Value {
    let sandbox = match SandboxPaths::read_file(sandbox_file) {
        Ok(sb) => sb,
        Err(err) => {
            return json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32001, "message": err.to_string() }
            });
        }
    };
    if let Err(err) = sandbox.check_not_expired() {
        return json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32001, "message": err.to_string() }
        });
    }

    let is_readonly = sandbox.execution_mode == "readonly";
    let filtered: Vec<Value> = all_gateway_tools()
        .into_iter()
        .filter(|tool| {
            let Some(name) = tool.get("name").and_then(Value::as_str) else {
                return false;
            };
            if is_readonly && OFFICE_WRITE_TOOLS.contains(&name) {
                return false;
            }
            sandbox.check_tool_allowed(name).is_ok()
        })
        .collect();

    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": { "tools": filtered }
    })
}

fn handle_tools_call(
    db: &Db,
    ro_conn: &Connection,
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

    let sandbox = match SandboxPaths::read_file(sandbox_file) {
        Ok(sb) => sb,
        Err(err) => return tool_err(id, &err.to_string()),
    };

    let session_opt = (!sandbox.session_id.is_empty()).then_some(sandbox.session_id.as_str());
    let project_opt = sandbox.project_id.as_deref();

    if let Err(err) = sandbox.check_tool_allowed(name) {
        let _ = db.log_audit(
            session_opt,
            project_opt,
            "gateway_tool_denied",
            &format!("{name}: {err}"),
        );
        return tool_err(id, &err.to_string());
    }

    let result = dispatch(db, ro_conn, &sandbox, config_dir, name, &args);
    match result {
        Ok(payload) => {
            let _ = db.log_audit(session_opt, project_opt, "gateway_tool_allowed", name);
            tool_ok(id, payload)
        }
        Err(err) => {
            let _ = db.log_audit(
                session_opt,
                project_opt,
                "gateway_tool_denied",
                &format!("{name}: {err}"),
            );
            tool_err(id, &err.to_string())
        }
    }
}

fn dispatch(
    db: &Db,
    ro_conn: &Connection,
    sandbox: &SandboxPaths,
    config_dir: Option<&Path>,
    name: &str,
    args: &Value,
) -> Result<Value, AppError> {
    if name == "search_sessions" {
        let query = args
            .get("query")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if query.is_empty() {
            return Err(AppError::Other("The query parameter is required".into()));
        }
        let session_id = args
            .get("sessionId")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(20)
            .clamp(1, 50) as usize;
        let scope = MemoryScope::from_sandbox(sandbox);
        let hits = memory_mcp::search_scoped(ro_conn, query, &scope, session_id, limit)?;
        return Ok(json!({ "hits": hits, "count": hits.len() }));
    }

    if OFFICE_ALL_TOOLS.contains(&name) {
        return office_mcp::dispatch_with_sandbox(db, sandbox, config_dir, name, args);
    }

    match name {
        "read_file" => read_file_masked(db, sandbox, config_dir, args),
        "list_files" => list_files_sandboxed(sandbox, args),
        other => Err(AppError::Other(format!("Unknown gateway tool: {other}"))),
    }
}

fn read_file_masked(
    db: &Db,
    sandbox: &SandboxPaths,
    config_dir: Option<&Path>,
    args: &Value,
) -> Result<Value, AppError> {
    let raw_path = args
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| AppError::Other("Missing required argument: path".into()))?;
    let max_bytes = args
        .get("maxBytes")
        .and_then(Value::as_u64)
        .unwrap_or(MAX_READ_BYTES as u64)
        .clamp(1, MAX_READ_BYTES as u64) as usize;

    let path = sandbox.check_path(raw_path, false)?;
    let bytes = std::fs::read(&path)?;
    let truncated = bytes.len() > max_bytes;
    let slice = if truncated {
        &bytes[..max_bytes]
    } else {
        &bytes[..]
    };
    let text = String::from_utf8_lossy(slice).into_owned();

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

    let (masked_text, masked_count) = if policy.reversible {
        let existing = if sandbox.session_id.is_empty() {
            Vec::new()
        } else {
            db.list_session_vault(&sandbox.session_id)?
        };
        let mut vault = SessionVault::with_clustering(
            &sandbox.session_id,
            &existing,
            profile.clustering.clone(),
        );
        let outcome = masking::mask_with_vault_profile::<fn(&str) -> Vec<DetectedSpan>>(
            &text, &policy, &mut vault, &profile, None,
        );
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
        (outcome.text, outcome.count)
    } else {
        let outcome = masking::mask_with_profile(&text, &policy, &profile);
        (outcome.text, outcome.count)
    };

    Ok(json!({
        "path": path.display().to_string(),
        "bytesRead": slice.len(),
        "truncated": truncated,
        "maskedCount": masked_count,
        "reversibleActive": policy.reversible,
        "content": masked_text,
    }))
}

fn list_files_sandboxed(sandbox: &SandboxPaths, args: &Value) -> Result<Value, AppError> {
    let raw_path = args
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| AppError::Other("Missing required argument: path".into()))?;
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(MAX_LIST_ENTRIES as u64)
        .clamp(1, MAX_LIST_ENTRIES as u64) as usize;

    let dir = sandbox.check_path(raw_path, false)?;
    if !dir.is_dir() {
        return Err(AppError::Other(format!(
            "Not a directory: {}",
            dir.display()
        )));
    }
    let mut entries = Vec::new();
    for item in std::fs::read_dir(&dir)? {
        let Ok(entry) = item else { continue };
        let child = entry.path();
        if sandbox.check_path(&child.to_string_lossy(), false).is_err() {
            continue;
        }
        let kind = if child.is_dir() { "dir" } else { "file" };
        entries.push(json!({
            "name": entry.file_name().to_string_lossy().to_string(),
            "kind": kind,
        }));
        if entries.len() >= limit {
            break;
        }
    }
    Ok(json!({
        "path": dir.display().to_string(),
        "entries": entries,
    }))
}

fn tool_ok(id: &Value, payload: Value) -> Value {
    let text = serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string());
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {
            "isError": false,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::NewSession;
    use crate::models::CreateProjectInput;
    use crate::sandbox::{self, CapabilityPreset};

    fn fixture(label: &str) -> (PathBuf, PathBuf, PathBuf, Db, Connection) {
        let root = std::env::temp_dir().join(format!("gh-gw-{label}-{}", uuid::Uuid::new_v4()));
        let cfg = root.join("cfg");
        let runtime = cfg.join("runtime");
        let project = root.join("proj");
        std::fs::create_dir_all(&runtime).unwrap();
        std::fs::create_dir_all(&project).unwrap();
        let db_path = cfg.join("g-harness.db");
        let db = Db::open(&db_path).expect("open db");
        let ro_conn = Connection::open_with_flags(
            &db_path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .expect("ro conn");
        (root, cfg, project, db, ro_conn)
    }

    #[test]
    fn gateway_filters_tools_list_by_envelope_preset_and_blocks_expired() {
        let (root, cfg, project, db, ro_conn) = fixture("filter");
        let runtime = cfg.join("runtime");
        let mut sb = sandbox::build(
            &cfg,
            &runtime,
            "sess-gw",
            "smart",
            &[project.display().to_string()],
            &[],
            &[],
        )
        .unwrap();
        sb.apply_preset(CapabilityPreset::RestrictedContractor);
        let sb_file = root.join("sandbox.json");
        sb.write_file(&sb_file).unwrap();

        let list = handle_request(
            &db,
            &ro_conn,
            &sb_file,
            Some(&cfg),
            &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
        )
        .unwrap();
        let names: Vec<&str> = list["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect();
        assert_eq!(names, vec!["read_file", "list_files"]);

        // Calling a disallowed tool fails closed and records an audit event.
        let denied = handle_request(
            &db,
            &ro_conn,
            &sb_file,
            Some(&cfg),
            &json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": { "name": "search_sessions", "arguments": { "query": "secret" } }
            }),
        )
        .unwrap();
        assert_eq!(denied["result"]["isError"], true);
        let audit = db.audit_events(10).unwrap();
        assert!(audit.iter().any(|e| e.kind == "gateway_tool_denied"));

        // Expired envelope fails closed on tools/list too.
        sb.expires_at = Some("2020-01-01T00:00:00Z".into());
        sb.write_file(&sb_file).unwrap();
        let expired = handle_request(
            &db,
            &ro_conn,
            &sb_file,
            Some(&cfg),
            &json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/list" }),
        )
        .unwrap();
        assert!(expired["error"]["message"]
            .as_str()
            .unwrap()
            .contains("expired"));

        drop(ro_conn);
        drop(db);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn gateway_read_file_masks_pii_into_vault_and_blocks_denied_paths() {
        let (root, cfg, project, db, ro_conn) = fixture("dlp");
        let runtime = cfg.join("runtime");
        let proj = db
            .insert_project(&CreateProjectInput {
                name: "Corp".into(),
                description: String::new(),
                folders: vec![project.display().to_string()],
                mcp_ids: Vec::new(),
            })
            .unwrap();
        let sess = db
            .insert_session(&NewSession {
                title: "GW Session",
                project_id: Some(&proj.id),
                connection_id: "c",
                model_id: "m",
                thinking_level: "medium",
                execution_mode: "readonly",
                mcp_ids: &[],
            })
            .unwrap();
        let mut policy = db.project_masking(Some(&proj.id)).unwrap();
        policy.reversible = true;
        db.set_project_masking(&proj.id, &policy).unwrap();

        let sample = project.join("customer.txt");
        std::fs::write(&sample, "Owner: alice@corp.example\n").unwrap();

        let mut sb = sandbox::build(
            &cfg,
            &runtime,
            &sess.id,
            "readonly",
            &[project.display().to_string()],
            &[],
            &[],
        )
        .unwrap();
        sb.project_id = Some(proj.id.clone());
        let sb_file = root.join("sandbox.json");
        sb.write_file(&sb_file).unwrap();

        let ok = handle_request(
            &db,
            &ro_conn,
            &sb_file,
            Some(&cfg),
            &json!({
                "jsonrpc": "2.0",
                "id": 10,
                "method": "tools/call",
                "params": { "name": "read_file", "arguments": { "path": sample.display().to_string() } }
            }),
        )
        .unwrap();
        assert_eq!(ok["result"]["isError"], false);
        let text = ok["result"]["content"][0]["text"].as_str().unwrap();
        assert!(
            text.contains("{{EMAIL_1}}"),
            "expected vault token in {text}"
        );
        assert!(!text.contains("alice@corp.example"));
        assert_eq!(db.list_session_vault(&sess.id).unwrap().len(), 1);

        // Attempting to read g-harness.db via gateway is blocked fail-closed.
        let blocked = handle_request(
            &db,
            &ro_conn,
            &sb_file,
            Some(&cfg),
            &json!({
                "jsonrpc": "2.0",
                "id": 11,
                "method": "tools/call",
                "params": { "name": "read_file", "arguments": { "path": cfg.join("g-harness.db").display().to_string() } }
            }),
        )
        .unwrap();
        assert_eq!(blocked["result"]["isError"], true);
        assert!(blocked["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Sandbox denies"));

        drop(ro_conn);
        drop(db);
        let _ = std::fs::remove_dir_all(&root);
    }
}

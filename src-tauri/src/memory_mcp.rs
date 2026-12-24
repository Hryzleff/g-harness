//! Minimal session-memory MCP server.
//!
//! Spawned by `pi` as `g-harness --mcp-memory`.
//! Speaks newline-delimited JSON-RPC over stdio (MCP stdio transport) and reads
//! harness SQLite read-only. Enforces live project/scope ACL from
//! `G_HARNESS_SANDBOX_FILE` on every call and queries the SQLite FTS5
//! `messages_fts` index for BM25-ranked, diacritic-insensitive matches.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};

use crate::error::AppError;
use crate::sandbox::SandboxPaths;

const PROTOCOL_VERSION: &str = "2024-11-05";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MemoryScope {
    /// Session belongs to a project: only messages from sessions in this
    /// project are searchable (never other projects or standalone chats).
    Project(String),
    /// Standalone session with no project: only projectless sessions
    /// (`project_id IS NULL`) are searchable (never any project's chats).
    StandaloneOnly,
}

impl MemoryScope {
    pub(crate) fn from_sandbox(sandbox: &SandboxPaths) -> Self {
        match sandbox
            .project_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(pid) => Self::Project(pid.to_string()),
            None => Self::StandaloneOnly,
        }
    }
}

pub fn run() {
    let db_path = match std::env::var("G_HARNESS_DB") {
        Ok(path) if !path.trim().is_empty() => path,
        _ => {
            eprintln!("[harness-memory] G_HARNESS_DB is not set");
            std::process::exit(2);
        }
    };
    let sandbox_file = std::env::var("G_HARNESS_SANDBOX_FILE")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from);
    let conn = match Connection::open_with_flags(
        Path::new(&db_path),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) {
        Ok(conn) => conn,
        Err(error) => {
            eprintln!("[harness-memory] could not open {db_path}: {error}");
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
                    "serverInfo": { "name": "harness-memory", "version": env!("CARGO_PKG_VERSION") }
                }
            })),
            "notifications/initialized" | "initialized" => None,
            "ping" => Some(json!({ "jsonrpc": "2.0", "id": id, "result": {} })),
            "tools/list" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "tools": [tool_schema()] }
            })),
            "tools/call" => Some(handle_call(
                &conn,
                sandbox_file.as_deref(),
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

pub(crate) fn tool_schema() -> Value {
    json!({
        "name": "search_sessions",
        "description": "Search current and past harness session messages within the active project scope. Use it to restore context after compaction or find details from earlier discussions. Cyrillic matching is case-insensitive.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "query": { "type": "string", "description": "Search string: keywords, file names, or entities" },
                "sessionId": { "type": "string", "description": "Restrict search to one session inside the allowed project scope (optional)" },
                "limit": { "type": "integer", "description": "Maximum results, default 20" }
            },
            "required": ["query"]
        }
    })
}

fn resolve_scope(sandbox_file: Option<&Path>) -> Result<MemoryScope, AppError> {
    if let Some(sb_path) = sandbox_file {
        let sandbox = SandboxPaths::read_file(sb_path)?;
        sandbox.check_tool_allowed("search_sessions")?;
        return Ok(MemoryScope::from_sandbox(&sandbox));
    }
    // Fail-closed when invoked outside a managed harness sandbox without an
    // explicit scope: only standalone (projectless) sessions are visible unless
    // G_HARNESS_PROJECT_ID pins a single project.
    match std::env::var("G_HARNESS_PROJECT_ID")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        Some(pid) => Ok(MemoryScope::Project(pid)),
        None => Ok(MemoryScope::StandaloneOnly),
    }
}

fn handle_call(
    conn: &Connection,
    sandbox_file: Option<&Path>,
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
    if name != "search_sessions" {
        return json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32602, "message": format!("Unknown tool: {name}") }
        });
    }
    let scope = match resolve_scope(sandbox_file) {
        Ok(scope) => scope,
        Err(err) => return tool_error(id, &err.to_string()),
    };
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    if query.is_empty() {
        return tool_error(id, "The query parameter is required");
    }
    let session_id = args
        .get("sessionId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(20)
        .clamp(1, 50) as usize;

    match search_scoped(conn, &query, &scope, session_id.as_deref(), limit) {
        Ok(hits) => {
            let text = if hits.is_empty() {
                format!("No results for \"{query}\".")
            } else {
                serde_json::to_string_pretty(&hits).unwrap_or_default()
            };
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "content": [{ "type": "text", "text": text }],
                    "isError": false
                }
            })
        }
        Err(error) => tool_error(id, &format!("Search error: {error}")),
    }
}

fn tool_error(id: &Value, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {
            "content": [{ "type": "text", "text": message }],
            "isError": true
        }
    })
}

pub(crate) fn search_scoped(
    conn: &Connection,
    query: &str,
    scope: &MemoryScope,
    session_id: Option<&str>,
    limit: usize,
) -> rusqlite::Result<Vec<Value>> {
    let Some(fts_query) = crate::db::build_fts_query(query) else {
        return Ok(Vec::new());
    };
    let capped = limit.clamp(1, 50) as i64;
    let needle = query.to_lowercase();
    let mut hits = Vec::new();

    match scope {
        MemoryScope::Project(pid) => {
            let mut stmt = conn.prepare(
                "SELECT m.session_id, s.title, m.role, m.content, m.created_at
                 FROM messages_fts
                 JOIN messages m ON m.id = messages_fts.message_id
                 JOIN sessions s ON s.id = m.session_id
                 WHERE messages_fts MATCH ?1
                   AND s.project_id = ?2
                   AND (?3 IS NULL OR m.session_id = ?3)
                 ORDER BY bm25(messages_fts), m.created_at DESC, m.rowid DESC
                 LIMIT ?4",
            )?;
            let mut rows = stmt.query(rusqlite::params![fts_query, pid, session_id, capped])?;
            while let Some(row) = rows.next()? {
                let content: String = row.get(3)?;
                hits.push(json!({
                    "sessionId": row.get::<_, String>(0)?,
                    "sessionTitle": row.get::<_, String>(1)?,
                    "role": row.get::<_, String>(2)?,
                    "snippet": snippet(&content, &needle),
                    "createdAt": row.get::<_, String>(4)?,
                }));
            }
        }
        MemoryScope::StandaloneOnly => {
            let mut stmt = conn.prepare(
                "SELECT m.session_id, s.title, m.role, m.content, m.created_at
                 FROM messages_fts
                 JOIN messages m ON m.id = messages_fts.message_id
                 JOIN sessions s ON s.id = m.session_id
                 WHERE messages_fts MATCH ?1
                   AND s.project_id IS NULL
                   AND (?2 IS NULL OR m.session_id = ?2)
                 ORDER BY bm25(messages_fts), m.created_at DESC, m.rowid DESC
                 LIMIT ?3",
            )?;
            let mut rows = stmt.query(rusqlite::params![fts_query, session_id, capped])?;
            while let Some(row) = rows.next()? {
                let content: String = row.get(3)?;
                hits.push(json!({
                    "sessionId": row.get::<_, String>(0)?,
                    "sessionTitle": row.get::<_, String>(1)?,
                    "role": row.get::<_, String>(2)?,
                    "snippet": snippet(&content, &needle),
                    "createdAt": row.get::<_, String>(4)?,
                }));
            }
        }
    }
    Ok(hits)
}

fn snippet(content: &str, needle: &str) -> String {
    let flat = content.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = flat.to_lowercase();
    let start = lower
        .find(needle)
        .or_else(|| {
            needle
                .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .find(|part| !part.is_empty())
                .and_then(|first| lower.find(first))
        })
        .map(|position| {
            flat[..position]
                .char_indices()
                .rev()
                .nth(40)
                .map(|(index, _)| index)
                .unwrap_or(0)
        })
        .unwrap_or(0);
    let mut text: String = flat.chars().skip(start).take(320).collect();
    if start > 0 {
        text.insert(0, '…');
    }
    if flat.chars().count() > start + 320 {
        text.push('…');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{Db, NewSession};
    use crate::models::CreateProjectInput;

    fn test_db(label: &str) -> (PathBuf, Db) {
        let dir = std::env::temp_dir().join(format!("gh-mem-mcp-{label}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir.join("g-harness.db")).expect("open db");
        (dir, db)
    }

    #[test]
    fn search_scoped_isolates_projects_and_standalone_via_fts5() {
        let (dir, db) = test_db("acl");
        let proj_a = db
            .insert_project(&CreateProjectInput {
                name: "Alpha".into(),
                description: String::new(),
                folders: Vec::new(),
                mcp_ids: Vec::new(),
            })
            .unwrap();
        let proj_b = db
            .insert_project(&CreateProjectInput {
                name: "Beta".into(),
                description: String::new(),
                folders: Vec::new(),
                mcp_ids: Vec::new(),
            })
            .unwrap();

        let sess_a = db
            .insert_session(&NewSession {
                title: "Alpha chat",
                project_id: Some(&proj_a.id),
                connection_id: "c",
                model_id: "m",
                thinking_level: "medium",
                execution_mode: "smart",
                mcp_ids: &[],
            })
            .unwrap();
        let sess_b = db
            .insert_session(&NewSession {
                title: "Beta secret",
                project_id: Some(&proj_b.id),
                connection_id: "c",
                model_id: "m",
                thinking_level: "medium",
                execution_mode: "smart",
                mcp_ids: &[],
            })
            .unwrap();
        let sess_solo = db
            .insert_session(&NewSession {
                title: "Standalone",
                project_id: None,
                connection_id: "c",
                model_id: "m",
                thinking_level: "medium",
                execution_mode: "smart",
                mcp_ids: &[],
            })
            .unwrap();

        db.insert_message(
            &sess_a.id,
            "user",
            "Конфиденциальный отчёт Альфа ORBITAL-CANARY-111",
            None,
            &[],
            "done",
        )
        .unwrap();
        db.insert_message(
            &sess_b.id,
            "user",
            "Конфиденциальный бюджет Бета ORBITAL-CANARY-222",
            None,
            &[],
            "done",
        )
        .unwrap();
        db.insert_message(
            &sess_solo.id,
            "user",
            "Личная заметка ORBITAL-CANARY-333",
            None,
            &[],
            "done",
        )
        .unwrap();

        let conn = Connection::open_with_flags(
            dir.join("g-harness.db"),
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .unwrap();

        // Project A sees only Project A (case-insensitive Cyrillic + token).
        let hits_a = search_scoped(
            &conn,
            "конфиденциальный",
            &MemoryScope::Project(proj_a.id.clone()),
            None,
            10,
        )
        .unwrap();
        assert_eq!(hits_a.len(), 1);
        assert_eq!(hits_a[0]["sessionId"], sess_a.id);
        assert!(hits_a[0]["snippet"]
            .as_str()
            .unwrap()
            .contains("ORBITAL-CANARY-111"));

        // Explicit cross-project sessionId bypass attempt is blocked fail-closed.
        let cross = search_scoped(
            &conn,
            "ORBITAL-CANARY-222",
            &MemoryScope::Project(proj_a.id.clone()),
            Some(&sess_b.id),
            10,
        )
        .unwrap();
        assert!(cross.is_empty(), "Project A must never read Project B");

        // Standalone chat sees standalone only, never Project A or Project B.
        let solo = search_scoped(
            &conn,
            "ORBITAL-CANARY",
            &MemoryScope::StandaloneOnly,
            None,
            10,
        )
        .unwrap();
        assert_eq!(solo.len(), 1);
        assert_eq!(solo[0]["sessionId"], sess_solo.id);

        drop(conn);
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn handle_call_fails_closed_on_missing_or_expired_sandbox() {
        let (dir, db) = test_db("expired");
        let conn = Connection::open_with_flags(
            dir.join("g-harness.db"),
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .unwrap();

        let missing = dir.join("missing-sandbox.json");
        let resp = handle_call(
            &conn,
            Some(&missing),
            &json!(1),
            Some(&json!({ "name": "search_sessions", "arguments": { "query": "test" } })),
        );
        assert_eq!(resp["result"]["isError"], true);

        let expired_path = dir.join("expired-sandbox.json");
        let expired = SandboxPaths {
            execution_mode: "readonly".into(),
            expires_at: Some("2020-01-01T00:00:00Z".into()),
            ..SandboxPaths::default()
        };
        expired.write_file(&expired_path).unwrap();
        let resp2 = handle_call(
            &conn,
            Some(&expired_path),
            &json!(2),
            Some(&json!({ "name": "search_sessions", "arguments": { "query": "test" } })),
        );
        assert_eq!(resp2["result"]["isError"], true);
        assert!(resp2["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("expired"));

        drop(conn);
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

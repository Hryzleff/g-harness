//! Minimal session-memory MCP server.
//!
//! Spawned by `pi` as `g-harness --mcp-memory`.
//! Speaks newline-delimited JSON-RPC over stdio (MCP stdio transport) and reads
//! harness SQLite read-only. Exposes the `search_sessions` tool.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;

use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};

const PROTOCOL_VERSION: &str = "2024-11-05";

pub fn run() {
    let db_path = match std::env::var("G_HARNESS_DB") {
        Ok(path) if !path.trim().is_empty() => path,
        _ => {
            eprintln!("[harness-memory] G_HARNESS_DB is not set");
            std::process::exit(2);
        }
    };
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
            "tools/call" => Some(handle_call(&conn, &id, request.get("params"))),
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

fn tool_schema() -> Value {
    json!({
        "name": "search_sessions",
        "description": "Search current and past harness session messages. Use it to restore context after compaction or find details from earlier discussions. Cyrillic matching is case-insensitive.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "query": { "type": "string", "description": "Search string: keywords, file names, or entities" },
                "sessionId": { "type": "string", "description": "Restrict search to one session (optional)" },
                "limit": { "type": "integer", "description": "Maximum results, default 20" }
            },
            "required": ["query"]
        }
    })
}

fn handle_call(conn: &Connection, id: &Value, params: Option<&Value>) -> Value {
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
        .map(str::to_string);
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(20)
        .clamp(1, 50) as usize;

    match search(conn, &query, session_id.as_deref(), limit) {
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

fn search(
    conn: &Connection,
    query: &str,
    session_id: Option<&str>,
    limit: usize,
) -> rusqlite::Result<Vec<Value>> {
    let needle = query.to_lowercase();
    let mut stmt = conn.prepare(
        "SELECT m.session_id, s.title, m.role, m.content, m.created_at
         FROM messages m JOIN sessions s ON s.id = m.session_id
         WHERE (?1 IS NULL OR m.session_id = ?1)
         ORDER BY m.created_at DESC, m.rowid DESC",
    )?;
    let mut rows = stmt.query(rusqlite::params![session_id])?;
    let mut hits = Vec::new();
    while let Some(row) = rows.next()? {
        let content: String = row.get(3)?;
        if !content.to_lowercase().contains(&needle) {
            continue;
        }
        hits.push(json!({
            "sessionId": row.get::<_, String>(0)?,
            "sessionTitle": row.get::<_, String>(1)?,
            "role": row.get::<_, String>(2)?,
            "snippet": snippet(&content, &needle),
            "createdAt": row.get::<_, String>(4)?,
        }));
        if hits.len() >= limit {
            break;
        }
    }
    Ok(hits)
}

fn snippet(content: &str, needle: &str) -> String {
    let flat = content.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = flat.to_lowercase();
    let start = lower
        .find(needle)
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

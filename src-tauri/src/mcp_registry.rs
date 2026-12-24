use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};
use tokio::net::TcpStream;
use tokio::time::timeout;

use crate::db::Db;
use crate::error::AppError;
use crate::models::McpServer;

fn invalid_field(key: &str, field: &str, expected: &str) -> AppError {
    AppError::Other(format!(
        "MCP server {key} has an invalid \"{field}\" field: expected {expected}"
    ))
}

fn string_field<'a>(
    key: &str,
    object: &'a Map<String, Value>,
    field: &str,
) -> Result<Option<&'a str>, AppError> {
    match object.get(field) {
        None => Ok(None),
        Some(Value::String(value)) => Ok(Some(value)),
        Some(_) => Err(invalid_field(key, field, "a string")),
    }
}

fn string_array_field(
    key: &str,
    object: &Map<String, Value>,
    field: &str,
) -> Result<Vec<String>, AppError> {
    let Some(value) = object.get(field) else {
        return Ok(Vec::new());
    };
    let Value::Array(items) = value else {
        return Err(invalid_field(key, field, "an array of strings"));
    };
    let mut result = Vec::with_capacity(items.len());
    for item in items {
        let Value::String(value) = item else {
            return Err(invalid_field(key, field, "an array of strings"));
        };
        result.push(value.clone());
    }
    Ok(result)
}

fn object_field(key: &str, object: &Map<String, Value>, field: &str) -> Result<Value, AppError> {
    match object.get(field) {
        None => Ok(json!({})),
        Some(value @ Value::Object(_)) => Ok(value.clone()),
        Some(_) => Err(invalid_field(key, field, "a JSON object")),
    }
}

/// Parses a caller-supplied MCP JSON document. Import is explicit: nothing is
/// read from disk, and every parsed server is owned by G Harness. Wrongly
/// typed fields are rejected by name instead of being silently emptied.
pub fn parse_mcp_json(text: &str) -> Result<Vec<McpServer>, AppError> {
    let value = serde_json::from_str::<Value>(text)
        .map_err(|error| AppError::Other(format!("Invalid MCP JSON: {error}")))?;
    let map = value
        .get("mcpServers")
        .or_else(|| value.get("servers"))
        .and_then(Value::as_object)
        .ok_or_else(|| {
            AppError::Other("MCP JSON must contain an \"mcpServers\" or \"servers\" object".into())
        })?;

    let mut result = Vec::new();
    for (key, entry) in map {
        let object = entry
            .as_object()
            .ok_or_else(|| AppError::Other(format!("MCP server {key} must be a JSON object")))?;
        let url = string_field(key, object, "url")?.unwrap_or_default();
        let command = string_field(key, object, "command")?.unwrap_or_default();
        let transport = if !url.is_empty() {
            "http"
        } else if !command.is_empty() {
            "stdio"
        } else {
            return Err(AppError::Other(format!(
                "MCP server {key} has neither url nor command"
            )));
        };
        let args = string_array_field(key, object, "args")?;
        let endpoint = if transport == "http" {
            url.to_string()
        } else {
            std::iter::once(command.to_string())
                .chain(args.iter().cloned())
                .collect::<Vec<_>>()
                .join(" ")
        };
        let exposure = string_field(key, object, "exposure")?
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("direct")
            .to_string();
        if exposure != "direct" && exposure != "codemode" {
            return Err(invalid_field(key, "exposure", "\"direct\" or \"codemode\""));
        }
        let tools = string_array_field(key, object, "tools")?;
        let description = object
            .get("description")
            .and_then(Value::as_str)
            .or_else(|| object.get("name").and_then(Value::as_str))
            .unwrap_or(key);
        let headers = object_field(key, object, "headers")?;
        let env = object_field(key, object, "env")?;
        let requires_key = headers
            .as_object()
            .is_some_and(|headers| !headers.is_empty())
            || env.as_object().is_some_and(|env| {
                env.values()
                    .filter_map(Value::as_str)
                    .any(|value| value.contains("${"))
            });
        result.push(McpServer {
            id: format!("mcp-{}", uuid::Uuid::new_v4()),
            name: description.to_string(),
            short_name: key.clone(),
            description: description.to_string(),
            transport: transport.to_string(),
            endpoint,
            exposure,
            tools,
            command: (transport == "stdio").then(|| command.to_string()),
            args,
            headers,
            env,
            enabled: true,
            requires_key,
            status: "unknown".into(),
            status_detail: None,
            latency_ms: None,
            last_checked_at: None,
            badge: None,
            category: Some("managed".into()),
        });
    }
    Ok(result)
}

pub struct HealthReport {
    pub status: String,
    pub detail: String,
    pub latency_ms: Option<i64>,
}

pub async fn healthcheck(db: &Db, server_id: &str) -> Result<McpServer, AppError> {
    let server = db.mcp_server(server_id)?;
    let started = Instant::now();
    let report = if server.transport == "http" {
        check_http(&server.endpoint).await
    } else {
        check_stdio(&server.endpoint)
    };
    let latency = report.latency_ms.or_else(|| {
        if report.status == "online" {
            Some(started.elapsed().as_millis() as i64)
        } else {
            None
        }
    });
    db.update_mcp_health(server_id, &report.status, Some(&report.detail), latency)?;
    db.mcp_server(server_id)
}

pub(crate) fn parse_http_host_port(endpoint: &str) -> Option<(String, u16)> {
    let trimmed = endpoint.trim();
    let parsed = url::Url::parse(trimmed).ok()?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return None;
    }
    let host = parsed.host_str()?.trim_matches(['[', ']']).to_string();
    if host.is_empty() {
        return None;
    }
    let port = parsed.port_or_known_default()?;
    Some((host, port))
}

async fn check_http(endpoint: &str) -> HealthReport {
    let Some((host, port)) = parse_http_host_port(endpoint) else {
        return HealthReport {
            status: "offline".into(),
            detail: "Invalid endpoint URL".into(),
            latency_ms: None,
        };
    };
    match timeout(
        Duration::from_millis(1800),
        TcpStream::connect((host.as_str(), port)),
    )
    .await
    {
        Ok(Ok(_)) => HealthReport {
            status: "online".into(),
            detail: format!("TCP connection to {host}:{port} established"),
            latency_ms: None,
        },
        Ok(Err(err)) => HealthReport {
            status: "offline".into(),
            detail: format!("No connection to {host}:{port} - {err}"),
            latency_ms: None,
        },
        Err(_) => HealthReport {
            status: "offline".into(),
            detail: format!("Connection timeout to {host}:{port} (1.8 s)"),
            latency_ms: None,
        },
    }
}

fn check_stdio(endpoint: &str) -> HealthReport {
    let command = endpoint.split_whitespace().next().unwrap_or_default();
    match find_in_path(command) {
        Some(path) => HealthReport {
            status: "online".into(),
            detail: format!("Launch command found: {}", path.display()),
            latency_ms: None,
        },
        None => HealthReport {
            status: "offline".into(),
            detail: format!("Command {command} not found in PATH"),
            latency_ms: None,
        },
    }
}

pub fn active_servers(db: &Db, session_mcp_ids: &[String]) -> Result<Vec<McpServer>, AppError> {
    Ok(db
        .mcp_servers()?
        .into_iter()
        .filter(|s| s.enabled && session_mcp_ids.contains(&s.id))
        .collect())
}

/// MCP config for pi: only the servers active in the session.
///
/// `exposure: "codemode"` is honoured only while the session's codemode switch
/// is on. With codemode off the server is written as `direct` instead of
/// disappearing: pi would otherwise auto-activate a codemode extension that
/// the bridge deliberately did not load, leaving a server with no reachable
/// tools. Direct is the only fallback that keeps the server visible.
/// Environment paths passed to the built-in `--mcp-office` native server.
pub struct OfficeMcpEnv<'a> {
    pub sandbox_file: &'a Path,
    pub config_dir: &'a Path,
}

fn resolve_self_mcp_binary() -> Result<std::path::PathBuf, AppError> {
    match std::env::var("G_HARNESS_MEMORY_BIN") {
        Ok(path) if !path.trim().is_empty() => {
            let path = std::path::PathBuf::from(path);
            if !path.is_file() {
                return Err(AppError::Other(format!(
                    "G_HARNESS_MEMORY_BIN does not name a file: {}",
                    path.display()
                )));
            }
            Ok(path)
        }
        _ => std::env::current_exe().map_err(|error| {
            AppError::Other(format!("Could not locate the current binary: {error}"))
        }),
    }
}

pub fn build_pi_mcp_config(
    servers: &[McpServer],
    db_path: &Path,
    include_memory: bool,
    sandbox_file: Option<&Path>,
    office_env: Option<OfficeMcpEnv<'_>>,
    codemode_enabled: bool,
) -> Result<Value, AppError> {
    let mut map = Map::new();

    if include_memory {
        let exe = resolve_self_mcp_binary()?;
        let mut env = Map::new();
        env.insert("G_HARNESS_DB".into(), json!(db_path));
        if let Some(sb) = sandbox_file {
            env.insert("G_HARNESS_SANDBOX_FILE".into(), json!(sb));
        }
        map.insert(
            "harness-memory".into(),
            json!({
                "command": exe,
                "args": ["--mcp-memory"],
                "env": env,
                "exposure": "direct",
                "description": "G Harness session memory"
            }),
        );
    }

    if let Some(office) = office_env {
        let exe = resolve_self_mcp_binary()?;
        map.insert(
            "harness-office".into(),
            json!({
                "command": exe,
                "args": ["--mcp-office"],
                "env": {
                    "G_HARNESS_DB": db_path,
                    "G_HARNESS_SANDBOX_FILE": office.sandbox_file,
                    "G_HARNESS_CONFIG_DIR": office.config_dir
                },
                "exposure": "direct",
                "description": "G Harness native Excel/CSV/PDF/DOCX engine with local reversible DLP"
            }),
        );
    }

    for server in servers {
        let mut entry = Map::new();
        let exposure = if codemode_enabled && server.exposure == "codemode" {
            "codemode"
        } else {
            "direct"
        };
        entry.insert("exposure".into(), json!(exposure));
        entry.insert("description".into(), json!(server.description));

        if server.transport == "http" {
            entry.insert("url".into(), json!(server.endpoint));
            let headers = server.headers.as_object().cloned().unwrap_or_default();
            if !headers.is_empty() {
                entry.insert("headers".into(), Value::Object(headers));
            }
        } else {
            let command = server.command.clone().unwrap_or_else(|| {
                server
                    .endpoint
                    .split_whitespace()
                    .next()
                    .unwrap_or_default()
                    .to_string()
            });
            let args: Vec<String> = if server.args.is_empty() {
                server
                    .endpoint
                    .split_whitespace()
                    .skip(1)
                    .map(str::to_string)
                    .collect()
            } else {
                server.args.clone()
            };
            entry.insert("command".into(), json!(command));
            entry.insert("args".into(), json!(args));

            let env_map = server.env.as_object().cloned().unwrap_or_default();
            entry.insert("env".into(), Value::Object(env_map));
        }

        map.insert(server.id.clone(), Value::Object(entry));
    }

    Ok(json!({
        "$schema": "https://pi.dev/schemas/mcp.schema.json",
        "mcpServers": map
    }))
}

/// The PATH a child spawned by this app would see: the login-shell snapshot
/// (which already merges the inherited PATH) when the probe produced one, the
/// process PATH otherwise. Health checks look up stdio commands with the same
/// PATH `pi` gets, so a server pi can start is never reported missing.
pub fn spawn_path() -> String {
    crate::shell_env::spawn_env()
        .remove("PATH")
        .unwrap_or_else(|| std::env::var("PATH").unwrap_or_default())
}

/// Looks `binary` up in the PATH this process passes to its children.
pub fn find_in_path(binary: &str) -> Option<std::path::PathBuf> {
    find_in_path_var(binary, &spawn_path())
}

/// Looks `binary` up in an explicit PATH value, honouring `PATHEXT` on Windows.
pub fn find_in_path_var(binary: &str, path: &str) -> Option<std::path::PathBuf> {
    if binary.is_empty() {
        return None;
    }
    let candidate = std::path::Path::new(binary);
    if candidate.is_absolute() && candidate.exists() {
        return Some(candidate.to_path_buf());
    }
    let exts: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".EXE;.CMD;.BAT".into())
            .split(';')
            .map(|s| s.to_lowercase())
            .collect()
    } else {
        vec![String::new()]
    };
    for dir in std::env::split_paths(path) {
        for ext in &exts {
            let file = if ext.is_empty() {
                dir.join(binary)
            } else {
                dir.join(format!("{binary}{ext}"))
            };
            if file.is_file() {
                return Some(file);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_mcp_json_returns_managed_stdio_servers() {
        let servers = parse_mcp_json(r#"{"mcpServers":{"x":{"command":"node","args":["s.js"]}}}"#)
            .expect("parsed");
        assert_eq!(servers.len(), 1);
        let server = &servers[0];
        assert!(server.id.starts_with("mcp-"), "{}", server.id);
        assert_eq!(server.short_name, "x");
        assert_eq!(server.transport, "stdio");
        assert_eq!(server.command.as_deref(), Some("node"));
        assert_eq!(server.args, vec!["s.js".to_string()]);
        assert!(server.enabled);
        assert_eq!(server.category.as_deref(), Some("managed"));
    }

    #[test]
    fn parse_mcp_json_preserves_env_headers_and_tools() {
        let servers = parse_mcp_json(
            r#"{
              "servers": {
                "local-tool": {
                  "command": "node",
                  "args": ["server.js"],
                  "tools": ["lookup_page"],
                  "env": { "TOKEN": "${LOCAL_TOOL_TOKEN}" },
                  "description": "Local tool"
                },
                "remote-tool": {
                  "url": "https://example.test/mcp",
                  "headers": { "Authorization": "Bearer ${REMOTE_TOKEN}" }
                }
              }
            }"#,
        )
        .expect("parsed");
        assert_eq!(servers.len(), 2);
        let local = servers
            .iter()
            .find(|s| s.short_name == "local-tool")
            .unwrap();
        assert!(local.id.starts_with("mcp-"));
        assert_eq!(local.transport, "stdio");
        assert_eq!(local.exposure, "direct");
        assert_eq!(local.tools, vec!["lookup_page".to_string()]);
        assert_eq!(local.env["TOKEN"], "${LOCAL_TOOL_TOKEN}");
        assert_eq!(local.description, "Local tool");
        assert!(local.requires_key);
        let remote = servers
            .iter()
            .find(|s| s.short_name == "remote-tool")
            .unwrap();
        assert_eq!(remote.transport, "http");
        assert_eq!(remote.exposure, "direct");
        assert_eq!(remote.endpoint, "https://example.test/mcp");
        assert_eq!(remote.headers["Authorization"], "Bearer ${REMOTE_TOKEN}");
    }

    #[test]
    fn parse_mcp_json_rejects_wrongly_typed_fields_by_server_and_field() {
        let cases = [
            (r#"{"command":"node","args":"--flag"}"#, "args"),
            (r#"{"command":"node","args":["ok",3]}"#, "args"),
            (r#"{"command":"node","tools":{"lookup":true}}"#, "tools"),
            (r#"{"command":"node","tools":["ok",3]}"#, "tools"),
            (
                r#"{"url":"https://example.test/mcp","headers":["a"]}"#,
                "headers",
            ),
            (r#"{"command":"node","env":"TOKEN=x"}"#, "env"),
            (r#"{"url":42,"command":"node"}"#, "url"),
            (
                r#"{"url":"https://example.test/mcp","command":true}"#,
                "command",
            ),
            (r#"{"command":"node","args":null}"#, "args"),
        ];
        for (entry, field) in cases {
            let document = format!(r#"{{"mcpServers":{{"bad-server":{entry}}}}}"#);
            let error = parse_mcp_json(&document).expect_err(field).to_string();
            assert!(error.contains("bad-server"), "{field}: {error}");
            assert!(
                error.contains(&format!("\"{field}\"")),
                "{field} must be named: {error}"
            );
        }
    }

    #[test]
    fn parse_mcp_json_accepts_a_valid_mixed_config() {
        let servers = parse_mcp_json(
            r#"{
              "mcpServers": {
                "stdio-one": {
                  "command": "npx",
                  "args": ["-y", "pkg"],
                  "tools": ["lookup", "write"],
                  "env": { "TOKEN": "${TOKEN}" }
                },
                "http-one": {
                  "url": "https://example.test/mcp",
                  "headers": { "Authorization": "Bearer x" },
                  "tools": []
                }
              }
            }"#,
        )
        .expect("valid mixed config");
        assert_eq!(servers.len(), 2);
        let stdio = servers
            .iter()
            .find(|server| server.short_name == "stdio-one")
            .expect("stdio");
        assert_eq!(stdio.transport, "stdio");
        assert_eq!(stdio.args, vec!["-y".to_string(), "pkg".to_string()]);
        assert_eq!(stdio.tools, vec!["lookup".to_string(), "write".to_string()]);
        assert_eq!(stdio.env["TOKEN"], "${TOKEN}");
        let http = servers
            .iter()
            .find(|server| server.short_name == "http-one")
            .expect("http");
        assert_eq!(http.transport, "http");
        assert!(http.tools.is_empty());
        assert_eq!(http.headers["Authorization"], "Bearer x");
    }

    #[test]
    fn parse_mcp_json_reads_and_validates_exposure() {
        let servers = parse_mcp_json(
            r#"{"mcpServers":{
                "heavy":{"command":"node","args":["db.js"],"exposure":"codemode"},
                "plain":{"command":"node","args":["plain.js"]}
            }}"#,
        )
        .expect("exposure config");
        assert_eq!(
            servers
                .iter()
                .find(|server| server.short_name == "heavy")
                .expect("heavy")
                .exposure,
            "codemode"
        );
        assert_eq!(
            servers
                .iter()
                .find(|server| server.short_name == "plain")
                .expect("plain")
                .exposure,
            "direct"
        );
        let error =
            parse_mcp_json(r#"{"mcpServers":{"bad":{"command":"node","exposure":"deferred"}}}"#)
                .expect_err("unknown exposure");
        assert!(error.to_string().contains("bad"), "{error}");
        assert!(error.to_string().contains("\"exposure\""), "{error}");
    }

    #[test]
    fn parse_mcp_json_rejects_a_document_without_a_server_map() {
        let error = parse_mcp_json(r#"{"other":{}}"#).expect_err("must reject");
        assert!(error.to_string().contains("mcpServers"), "{error}");
    }

    #[test]
    fn parse_mcp_json_rejects_a_server_without_transport() {
        let error = parse_mcp_json(r#"{"mcpServers":{"broken":{"description":"none"}}}"#)
            .expect_err("must reject");
        assert!(
            error
                .to_string()
                .contains("MCP server broken has neither url nor command"),
            "{error}"
        );
    }

    #[test]
    fn parse_mcp_json_rejects_invalid_json() {
        assert!(parse_mcp_json("{").is_err());
    }

    #[test]
    fn parse_http_host_port_respects_custom_ports_and_ipv6() {
        assert_eq!(
            parse_http_host_port("http://127.0.0.1:4780/mcp"),
            Some(("127.0.0.1".into(), 4780))
        );
        assert_eq!(
            parse_http_host_port("https://mcp.example.com:8443/sse"),
            Some(("mcp.example.com".into(), 8443))
        );
        assert_eq!(
            parse_http_host_port("http://localhost/mcp"),
            Some(("localhost".into(), 80))
        );
        assert_eq!(
            parse_http_host_port("https://mcp.example.com"),
            Some(("mcp.example.com".into(), 443))
        );
        assert_eq!(
            parse_http_host_port("http://[::1]:4780/mcp"),
            Some(("::1".into(), 4780))
        );
        assert_eq!(parse_http_host_port("ftp://example.com:21"), None);
        assert_eq!(parse_http_host_port("not-a-url"), None);
    }

    #[test]
    fn memory_tool_is_exposed_only_when_policy_allows_it() {
        let path = Path::new("/data/g-harness.db");
        let sb = Path::new("/data/sandbox.json");
        let disabled = build_pi_mcp_config(&[], path, false, Some(sb), None, false).unwrap();
        assert!(disabled["mcpServers"].get("harness-memory").is_none());
        let enabled = build_pi_mcp_config(&[], path, true, Some(sb), None, false).unwrap();
        let entry = &enabled["mcpServers"]["harness-memory"];
        assert_eq!(entry["exposure"], "direct");
        assert_eq!(entry["args"][0], "--mcp-memory");
        assert_eq!(entry["env"]["G_HARNESS_DB"], "/data/g-harness.db");
        assert_eq!(entry["env"]["G_HARNESS_SANDBOX_FILE"], "/data/sandbox.json");
    }

    #[test]
    fn codemode_exposure_falls_back_to_direct_when_codemode_is_off() {
        let path = Path::new("/data/g-harness.db");
        let server = McpServer {
            id: "mcp-heavy".into(),
            name: "Heavy DB".into(),
            short_name: "heavy".into(),
            description: "Many tools".into(),
            transport: "stdio".into(),
            endpoint: "node db.js".into(),
            exposure: "codemode".into(),
            tools: Vec::new(),
            command: Some("node".into()),
            args: vec!["db.js".into()],
            headers: serde_json::json!({}),
            env: serde_json::json!({}),
            enabled: true,
            requires_key: false,
            status: "unknown".into(),
            status_detail: None,
            latency_ms: None,
            last_checked_at: None,
            badge: None,
            category: Some("managed".into()),
        };
        let off = build_pi_mcp_config(
            std::slice::from_ref(&server),
            path,
            false,
            None,
            None,
            false,
        )
        .expect("codemode off");
        assert_eq!(off["mcpServers"]["mcp-heavy"]["exposure"], "direct");
        let on = build_pi_mcp_config(std::slice::from_ref(&server), path, false, None, None, true)
            .expect("codemode on");
        assert_eq!(on["mcpServers"]["mcp-heavy"]["exposure"], "codemode");
    }
}

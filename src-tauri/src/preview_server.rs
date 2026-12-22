//! Token-gated loopback HTTP preview server for local HTML/SVG files and
//! validated local/web preview URLs.
//!
//! Every local file request is confined to the chat session's canonical
//! `read_roots` / `write_roots` (never `deny_roots`), so generated HTML
//! dashboards and multi-file web prototypes load relative CSS/JS/images
//! cleanly inside G Harness's built-in Preview pane without `file://` CORS
//! issues or exposing arbitrary filesystem paths.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use url::Url;
use uuid::Uuid;

use crate::db::Db;
use crate::error::AppError;
use crate::os_sandbox::{canonicalize_best_effort, strip_verbatim_prefix};

pub const PREVIEW_OPEN_EVENT: &str = "preview-open";
const MAX_REQUEST_BYTES: usize = 16 * 1024;
const MAX_ASSET_BYTES: u64 = 25 * 1024 * 1024;
const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PreviewPayload {
    pub session_id: String,
    /// `"file"` for sandboxed local files served via loopback HTTP, or `"url"`
    /// for validated `http://` / `https://` URLs.
    pub kind: String,
    pub url: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_path: Option<String>,
}

#[derive(Debug, Clone)]
struct MountEntry {
    root: PathBuf,
    deny_roots: Vec<PathBuf>,
}

pub struct PreviewServer {
    port: u16,
    token: String,
    mounts: Mutex<HashMap<String, MountEntry>>,
}

impl PreviewServer {
    /// Binds a loopback HTTP listener on `127.0.0.1:0` synchronously (suitable
    /// for Tauri `setup`) and returns `(server, std_listener)`.
    pub fn bind() -> Result<(Arc<Self>, std::net::TcpListener), AppError> {
        let std_listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        std_listener.set_nonblocking(true)?;
        let port = std_listener.local_addr()?.port();
        let server = Arc::new(Self {
            port,
            token: Uuid::new_v4().simple().to_string(),
            mounts: Mutex::new(HashMap::new()),
        });
        Ok((server, std_listener))
    }

    /// Lightweight unstarted instance for unit tests that construct `AppState`
    /// without binding a TCP port.
    #[allow(dead_code)]
    pub fn new_unstarted() -> Self {
        Self {
            port: 0,
            token: Uuid::new_v4().simple().to_string(),
            mounts: Mutex::new(HashMap::new()),
        }
    }

    #[allow(dead_code)]
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Runs the loopback HTTP accept loop until the Tokio runtime stops.
    pub async fn run_http_loop(self: Arc<Self>, std_listener: std::net::TcpListener) {
        let listener = match TcpListener::from_std(std_listener) {
            Ok(listener) => listener,
            Err(err) => {
                eprintln!("[g-harness] preview server failed to enter tokio runtime: {err}");
                return;
            }
        };
        loop {
            let Ok((stream, _addr)) = listener.accept().await else {
                continue;
            };
            let server = self.clone();
            tokio::spawn(async move {
                server.handle_connection(stream).await;
            });
        }
    }

    /// Resolves either an `http(s)://` URL or a local file path inside
    /// `session_id`'s sandbox and returns the [`PreviewPayload`] for the UI.
    pub fn resolve_target(
        &self,
        db: &Db,
        runtime_dir: &Path,
        session_id: &str,
        raw_target: &str,
        title: Option<&str>,
        cwd: Option<&str>,
    ) -> Result<PreviewPayload, AppError> {
        let trimmed = raw_target.trim();
        if trimmed.is_empty() {
            return Err(AppError::Other("Preview target must not be empty".into()));
        }

        if looks_like_url_scheme(trimmed) {
            let parsed = validate_http_url(trimmed)?;
            let fallback_title = parsed
                .host_str()
                .map(|host| match parsed.port() {
                    Some(port) => format!("{host}:{port}"),
                    None => host.to_string(),
                })
                .unwrap_or_else(|| parsed.as_str().to_string());
            let clean_title = title
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .unwrap_or(&fallback_title)
                .to_string();
            return Ok(PreviewPayload {
                session_id: session_id.to_string(),
                kind: "url".into(),
                url: parsed.to_string(),
                title: clean_title,
                file_path: None,
            });
        }

        let session = db.get_session(session_id)?;
        let project = match session.project_id.as_deref() {
            Some(project_id) => Some(db.project(project_id)?),
            None => None,
        };
        let folders = crate::commands::effective_project_folders(&session, project.as_ref());
        let sandbox = crate::sandbox::build(
            db.config_dir(),
            runtime_dir,
            session_id,
            &session.execution_mode,
            &folders,
            &[],
            &[],
        )?;

        let allowed_roots: Vec<PathBuf> = sandbox
            .read_roots
            .iter()
            .chain(sandbox.write_roots.iter())
            .filter_map(|root| canonicalize_best_effort(root))
            .collect();
        let deny_roots: Vec<PathBuf> = sandbox
            .deny_roots
            .iter()
            .map(|root| canonicalize_best_effort(root).unwrap_or_else(|| root.clone()))
            .collect();

        let candidate = resolve_local_candidate(trimmed, cwd, &folders, &allowed_roots)?;
        let mut canonical = std::fs::canonicalize(&candidate).map_err(|err| {
            AppError::Other(format!(
                "Preview file not found ({}): {err}",
                strip_verbatim_prefix(&candidate).display()
            ))
        })?;
        if canonical.is_dir() {
            let index = canonical.join("index.html");
            if let Ok(canon_index) = std::fs::canonicalize(&index) {
                canonical = canon_index;
            }
        }
        if !canonical.is_file() {
            return Err(AppError::Other(format!(
                "Preview target is not a file: {}",
                strip_verbatim_prefix(&canonical).display()
            )));
        }
        if deny_roots
            .iter()
            .any(|denied| canonical.starts_with(denied))
        {
            return Err(AppError::Other(format!(
                "Preview sandbox denies runtime path: {trimmed}"
            )));
        }

        // Longest matching root keeps relative asset paths scoped tightly to the
        // project folder or workspace containing the target file.
        let matched_root = allowed_roots
            .iter()
            .filter(|root| canonical.starts_with(root))
            .max_by_key(|root| root.as_os_str().len())
            .cloned()
            .ok_or_else(|| {
                AppError::Other(format!(
                    "Preview file is outside the session project/workspace: {trimmed}"
                ))
            })?;

        let rel = canonical
            .strip_prefix(&matched_root)
            .map_err(|_| AppError::Other("Failed to compute relative preview path".into()))?;
        let encoded_rel = encode_rel_path(rel)?;
        let mount_id = self.register_mount(matched_root, deny_roots);

        let clean_path = strip_verbatim_prefix(&canonical);
        let fallback_title = clean_path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("Preview")
            .to_string();
        let clean_title = title
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .unwrap_or(&fallback_title)
            .to_string();

        let rel_display = rel.to_string_lossy().replace('\\', "/");

        Ok(PreviewPayload {
            session_id: session_id.to_string(),
            kind: "file".into(),
            url: format!(
                "http://127.0.0.1:{}/p/{}/{}/{}",
                self.port, self.token, mount_id, encoded_rel
            ),
            title: clean_title,
            file_path: Some(if rel_display.is_empty() {
                clean_path.display().to_string()
            } else {
                rel_display
            }),
        })
    }

    fn register_mount(&self, root: PathBuf, deny_roots: Vec<PathBuf>) -> String {
        let mut mounts = self
            .mounts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for (id, entry) in mounts.iter() {
            if entry.root == root && entry.deny_roots == deny_roots {
                return id.clone();
            }
        }
        let id = Uuid::new_v4().simple().to_string()[..12].to_string();
        mounts.insert(id.clone(), MountEntry { root, deny_roots });
        id
    }

    async fn handle_connection(self: Arc<Self>, mut stream: tokio::net::TcpStream) {
        let mut buf = Vec::with_capacity(2048);
        let read_result = tokio::time::timeout(HEADER_READ_TIMEOUT, async {
            let mut tmp = [0u8; 2048];
            while buf.len() < MAX_REQUEST_BYTES {
                match stream.read(&mut tmp).await {
                    Ok(0) => break,
                    Ok(n) => {
                        buf.extend_from_slice(&tmp[..n]);
                        if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                            break;
                        }
                    }
                    Err(_) => return false,
                }
            }
            true
        })
        .await;
        if !matches!(read_result, Ok(true)) {
            return;
        }

        let head = String::from_utf8_lossy(&buf);
        let Some(request_line) = head.lines().next() else {
            return;
        };
        let mut parts = request_line.split_whitespace();
        let method = parts.next().unwrap_or("");
        let target = parts.next().unwrap_or("");
        if method != "GET" && method != "HEAD" {
            let _ = write_status(
                &mut stream,
                405,
                "Method Not Allowed",
                b"Method Not Allowed",
            )
            .await;
            return;
        }
        let path_only = target
            .split('?')
            .next()
            .unwrap_or("")
            .split('#')
            .next()
            .unwrap_or("");

        let segments: Vec<&str> = path_only
            .trim_start_matches('/')
            .split('/')
            .filter(|s| !s.is_empty())
            .collect();
        if segments.len() < 4 || segments[0] != "p" {
            let _ = write_status(&mut stream, 404, "Not Found", b"Not Found").await;
            return;
        }
        if segments[1] != self.token {
            let _ = write_status(&mut stream, 403, "Forbidden", b"Forbidden").await;
            return;
        }
        let mount_id = segments[2];
        let mount = {
            let mounts = self
                .mounts
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            mounts.get(mount_id).cloned()
        };
        let Some(mount) = mount else {
            let _ = write_status(&mut stream, 404, "Not Found", b"Mount not found").await;
            return;
        };

        let Some(rel_path) = decode_safe_rel_path(&segments[3..]) else {
            let _ = write_status(&mut stream, 403, "Forbidden", b"Invalid path").await;
            return;
        };
        let joined = mount.root.join(&rel_path);
        let Ok(mut canonical) = std::fs::canonicalize(&joined) else {
            let _ = write_status(&mut stream, 404, "Not Found", b"Not Found").await;
            return;
        };
        if canonical.is_dir() {
            let Ok(index) = std::fs::canonicalize(canonical.join("index.html")) else {
                let _ = write_status(&mut stream, 404, "Not Found", b"Not Found").await;
                return;
            };
            canonical = index;
        }
        if !canonical.starts_with(&mount.root)
            || mount
                .deny_roots
                .iter()
                .any(|denied| canonical.starts_with(denied))
        {
            let _ = write_status(&mut stream, 403, "Forbidden", b"Forbidden").await;
            return;
        }
        let Ok(metadata) = std::fs::metadata(&canonical) else {
            let _ = write_status(&mut stream, 404, "Not Found", b"Not Found").await;
            return;
        };
        if !metadata.is_file() {
            let _ = write_status(&mut stream, 404, "Not Found", b"Not Found").await;
            return;
        }
        if metadata.len() > MAX_ASSET_BYTES {
            let _ = write_status(&mut stream, 413, "Payload Too Large", b"File too large").await;
            return;
        }
        let Ok(bytes) = tokio::fs::read(&canonical).await else {
            let _ = write_status(&mut stream, 500, "Internal Server Error", b"Read failed").await;
            return;
        };
        let mime = mime_for_path(&canonical);
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
            bytes.len()
        );
        if stream.write_all(header.as_bytes()).await.is_err() {
            return;
        }
        if method == "GET" {
            let _ = stream.write_all(&bytes).await;
        }
        let _ = stream.shutdown().await;
    }
}

/// Validates an external/preview URL strictly to `http://` or `https://`.
pub fn validate_http_url(raw: &str) -> Result<Url, AppError> {
    let parsed = Url::parse(raw.trim())
        .map_err(|err| AppError::Other(format!("Invalid preview URL \"{raw}\": {err}")))?;
    match parsed.scheme() {
        "http" | "https" => Ok(parsed),
        other => Err(AppError::Other(format!(
            "Unsupported URL scheme \"{other}\": only http:// and https:// are allowed"
        ))),
    }
}

fn looks_like_url_scheme(raw: &str) -> bool {
    // Distinguish URL schemes (`http://`, `https://`, `javascript:`, `file://`)
    // from Windows drive letters (`C:\foo`, `D:/bar`).
    let Some((scheme, _rest)) = raw.split_once(':') else {
        return false;
    };
    scheme.len() > 1
        && scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
}

fn resolve_local_candidate(
    raw: &str,
    cwd: Option<&str>,
    folders: &[String],
    allowed_roots: &[PathBuf],
) -> Result<PathBuf, AppError> {
    let path = Path::new(raw);
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    if let Some(base) = cwd.map(str::trim).filter(|c| !c.is_empty()) {
        let joined = Path::new(base).join(path);
        if joined.is_file() || joined.join("index.html").is_file() {
            return Ok(joined);
        }
    }
    for folder in folders {
        let joined = Path::new(folder).join(path);
        if joined.is_file() || joined.join("index.html").is_file() {
            return Ok(joined);
        }
    }
    for root in allowed_roots {
        let joined = root.join(path);
        if joined.is_file() || joined.join("index.html").is_file() {
            return Ok(joined);
        }
    }
    Err(AppError::Other(format!(
        "Preview file not found in project or workspace: {raw}"
    )))
}

fn encode_rel_path(rel: &Path) -> Result<String, AppError> {
    let mut encoded = Vec::new();
    for component in rel.components() {
        match component {
            Component::Normal(part) => {
                let text = part
                    .to_str()
                    .ok_or_else(|| AppError::Other("Non-UTF-8 path in preview".into()))?;
                encoded.push(percent_encode_segment(text));
            }
            _ => {
                return Err(AppError::Other(
                    "Invalid relative path component in preview".into(),
                ))
            }
        }
    }
    if encoded.is_empty() {
        return Err(AppError::Other("Empty preview relative path".into()));
    }
    Ok(encoded.join("/"))
}

fn percent_encode_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(*byte as char);
        } else {
            out.push_str(&format!("%{:02X}", byte));
        }
    }
    out
}

fn percent_decode_segment(segment: &str) -> Option<String> {
    let bytes = segment.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = (bytes[i + 1] as char).to_digit(16)?;
            let lo = (bytes[i + 2] as char).to_digit(16)?;
            out.push(((hi << 4) | lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn decode_safe_rel_path(segments: &[&str]) -> Option<PathBuf> {
    if segments.is_empty() {
        return None;
    }
    let mut rel = PathBuf::new();
    for raw in segments {
        let decoded = percent_decode_segment(raw)?;
        if decoded.is_empty()
            || decoded == "."
            || decoded == ".."
            || decoded.contains('/')
            || decoded.contains('\\')
            || decoded.contains('\0')
            || decoded.contains(':')
        {
            return None;
        }
        rel.push(decoded);
    }
    Some(rel)
}

fn mime_for_path(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .as_deref()
    {
        Some("html" | "htm") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js" | "mjs" | "cjs") => "application/javascript; charset=utf-8",
        Some("json" | "map") => "application/json; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("ico") => "image/x-icon",
        Some("woff") => "font/woff",
        Some("woff2") => "font/woff2",
        Some("ttf") => "font/ttf",
        Some("otf") => "font/otf",
        Some("txt" | "log" | "csv") => "text/plain; charset=utf-8",
        Some("md" | "markdown") => "text/markdown; charset=utf-8",
        Some("xml") => "application/xml; charset=utf-8",
        Some("pdf") => "application/pdf",
        Some("mp4") => "video/mp4",
        Some("webm") => "video/webm",
        Some("wasm") => "application/wasm",
        _ => "application/octet-stream",
    }
}

async fn write_status(
    stream: &mut tokio::net::TcpStream,
    code: u16,
    reason: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let header = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes()).await?;
    stream.write_all(body).await?;
    stream.shutdown().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{Db, NewSession};
    use crate::models::CreateProjectInput;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn http_get(port: u16, path: &str) -> (u16, String, String) {
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .expect("connect preview server");
        let req = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
        stream.write_all(req.as_bytes()).await.unwrap();
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).await.unwrap();
        let text = String::from_utf8_lossy(&raw).to_string();
        let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
        let status = head
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|code| code.parse::<u16>().ok())
            .unwrap_or(0);
        (status, head.to_string(), body.to_string())
    }

    #[test]
    fn validate_http_url_allows_only_http_and_https() {
        assert!(validate_http_url("http://localhost:3000/app").is_ok());
        assert!(validate_http_url("https://example.com/report").is_ok());
        assert!(validate_http_url("javascript:alert(1)").is_err());
        assert!(validate_http_url("file:///etc/passwd").is_err());
        assert!(validate_http_url("data:text/html,<h1>x</h1>").is_err());
    }

    #[tokio::test]
    async fn preview_server_serves_sandboxed_html_and_blocks_traversal_and_bad_tokens() {
        let root = std::env::temp_dir().join(format!("gh-preview-{}", Uuid::new_v4()));
        let config_dir = root.join("config");
        let runtime_dir = config_dir.join("runtime");
        let project_dir = root.join("project");
        let outside_dir = root.join("outside");
        std::fs::create_dir_all(&runtime_dir).unwrap();
        std::fs::create_dir_all(&project_dir).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();

        let html_file = project_dir.join("dashboard.html");
        let css_file = project_dir.join("style.css");
        let outside_file = outside_dir.join("secret.html");
        std::fs::write(&html_file, "<h1>Live Preview</h1>").unwrap();
        std::fs::write(&css_file, "body { color: red; }").unwrap();
        std::fs::write(&outside_file, "top secret").unwrap();

        let db = Db::open(&config_dir.join("g-harness.db")).unwrap();
        let project = db
            .insert_project(&CreateProjectInput {
                name: "Demo".into(),
                description: String::new(),
                folders: vec![project_dir.display().to_string()],
                mcp_ids: Vec::new(),
            })
            .unwrap();
        let session = db
            .insert_session(&NewSession {
                title: "Preview test",
                connection_id: "c1",
                model_id: "m1",
                thinking_level: "medium",
                execution_mode: "smart",
                mcp_ids: &[],
                project_id: Some(&project.id),
            })
            .unwrap();

        let (server, listener) = PreviewServer::bind().unwrap();
        let port = server.port();
        let handle = tokio::spawn(server.clone().run_http_loop(listener));

        // 1. Relative HTML file resolves inside project folder and serves with text/html.
        let payload = server
            .resolve_target(&db, &runtime_dir, &session.id, "dashboard.html", None, None)
            .expect("resolve dashboard.html");
        assert_eq!(payload.kind, "file");
        assert_eq!(payload.title, "dashboard.html");
        let parsed = Url::parse(&payload.url).unwrap();
        let (status, headers, body) = http_get(port, parsed.path()).await;
        assert_eq!(status, 200);
        assert!(headers.contains("text/html; charset=utf-8"));
        assert_eq!(body, "<h1>Live Preview</h1>");

        // 2. Relative sibling CSS asset resolves under the same mount.
        let css_path = parsed.path().replace("dashboard.html", "style.css");
        let (css_status, css_headers, css_body) = http_get(port, &css_path).await;
        assert_eq!(css_status, 200);
        assert!(css_headers.contains("text/css; charset=utf-8"));
        assert_eq!(css_body, "body { color: red; }");

        // 3. Wrong token is rejected with 403.
        let bad_token_path = parsed.path().replace(&server.token, "wrongtoken");
        let (bad_status, _, _) = http_get(port, &bad_token_path).await;
        assert_eq!(bad_status, 403);

        // 4. Path traversal is rejected with 403.
        let traversal_path = parsed
            .path()
            .replace("dashboard.html", "%2e%2e/outside/secret.html");
        let (trav_status, _, _) = http_get(port, &traversal_path).await;
        assert_eq!(trav_status, 403);

        // 5. Resolving a file outside the sandbox fails closed.
        let outside_err = server.resolve_target(
            &db,
            &runtime_dir,
            &session.id,
            &outside_file.display().to_string(),
            None,
            None,
        );
        assert!(outside_err.is_err());

        // 6. Subdirectory resolves to index.html inside mount.
        let sub_dir = project_dir.join("docs");
        std::fs::create_dir_all(&sub_dir).unwrap();
        std::fs::write(sub_dir.join("index.html"), "<h2>Docs Index</h2>").unwrap();
        let docs_path = parsed.path().replace("dashboard.html", "docs/");
        let (docs_status, _, docs_body) = http_get(port, &docs_path).await;
        assert_eq!(docs_status, 200);
        assert_eq!(docs_body, "<h2>Docs Index</h2>");

        // 7. Localhost URL resolves as kind="url".
        let url_payload = server
            .resolve_target(
                &db,
                &runtime_dir,
                &session.id,
                "http://localhost:5173/demo",
                Some("Dev App"),
                None,
            )
            .expect("resolve localhost url");
        assert_eq!(url_payload.kind, "url");
        assert_eq!(url_payload.title, "Dev App");
        assert_eq!(url_payload.url, "http://localhost:5173/demo");

        handle.abort();
        let _ = std::fs::remove_dir_all(root);
    }
}

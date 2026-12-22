use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use g_harness_lib::test_support::{
    apply_learning, build_learn_prompt, extract_proposal, list_slash_commands, Attachment, Db,
    GenerationContext, MaskingPolicy, ModelConnectionInput, NewSession, PiBridge, PiPool, Project,
};
use g_harness_lib::AppState;
use serde_json::{json, Value};
use tauri::{Listener, Manager};

const MODEL: &str = "mock-model";

fn e2e_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn bin_path() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_g-harness"))
}

fn add_git_bash_to_path() {
    let candidates = [
        PathBuf::from(r"C:\Program Files\Git\bin"),
        PathBuf::from(r"C:\Program Files\Git\usr\bin"),
    ];
    let mut path = std::env::var("PATH").unwrap_or_default();
    for candidate in candidates {
        if candidate.is_dir()
            && !path
                .to_lowercase()
                .contains(&candidate.to_string_lossy().to_lowercase())
        {
            path = format!("{};{}", candidate.display(), path);
        }
    }
    std::env::set_var("PATH", path);
    std::env::set_var("G_HARNESS_MEMORY_BIN", bin_path());
}

#[derive(Clone)]
struct MockReply {
    text: Option<String>,
    reasoning: Option<String>,
    tool_calls: Vec<(String, Value)>,
}

impl MockReply {
    fn text(text: impl Into<String>) -> Self {
        Self {
            text: Some(text.into()),
            reasoning: None,
            tool_calls: Vec::new(),
        }
    }

    fn tool(name: impl Into<String>, args: Value) -> Self {
        Self {
            text: None,
            reasoning: None,
            tool_calls: vec![(name.into(), args)],
        }
    }

    fn text_and_tool(text: impl Into<String>, name: impl Into<String>, args: Value) -> Self {
        Self {
            text: Some(text.into()),
            reasoning: None,
            tool_calls: vec![(name.into(), args)],
        }
    }
}

type Decider = dyn Fn(&str, &str) -> bool + Send + Sync;

type Handler = dyn Fn(usize, &Value) -> MockReply + Send + Sync;

struct MockServer {
    addr: String,
    requests: Arc<Mutex<Vec<Value>>>,
    stop: Arc<AtomicBool>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl MockServer {
    fn start(handler: impl Fn(usize, &Value) -> MockReply + Send + Sync + 'static) -> Self {
        Self::start_on(0, handler)
    }

    fn start_on(
        port: u16,
        handler: impl Fn(usize, &Value) -> MockReply + Send + Sync + 'static,
    ) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", port)).expect("bind mock model");
        listener
            .set_nonblocking(true)
            .expect("nonblocking mock model");
        let addr = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let handler: Arc<Handler> = Arc::new(handler);
        let counter = Arc::new(AtomicUsize::new(0));
        let captured_requests = requests.clone();
        let captured_stop = stop.clone();
        let join = std::thread::spawn(move || {
            while !captured_stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let handler = handler.clone();
                        let requests = captured_requests.clone();
                        let counter = counter.clone();
                        std::thread::spawn(move || {
                            let mut connection = HttpConnection::new(stream);
                            while let Some(body) = connection.read_request() {
                                if connection.path == "/api/show" && connection.method == "POST" {
                                    write_json(
                                        &mut connection.stream,
                                        &json!({
                                            "model_info": {
                                                "general.architecture": "deepseek_v41",
                                                "deepseek_v41.context_length": 1_048_576
                                            },
                                            "capabilities": ["completion", "thinking", "vision"]
                                        }),
                                    );
                                    continue;
                                }
                                if connection.path.ends_with("/models") {
                                    write_json(
                                        &mut connection.stream,
                                        &json!({
                                            "data": [{
                                                "id": "deepseek-v41",
                                                "context_length": 1_048_576
                                            }]
                                        }),
                                    );
                                    continue;
                                }
                                let index = counter.fetch_add(1, Ordering::SeqCst);
                                requests.lock().unwrap().push(body.clone());
                                let reply = handler(index, &body);
                                write_sse(&mut connection.stream, &body, reply, index);
                            }
                        });
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            addr,
            requests,
            stop,
            join: Some(join),
        }
    }

    fn base_url(&self) -> String {
        format!("http://{}/v1", self.addr)
    }

    fn requests(&self) -> Vec<Value> {
        self.requests.lock().unwrap().clone()
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn header_end(bytes: &[u8]) -> Option<usize> {
    bytes
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .map(|index| index + 4)
}

struct HttpConnection {
    stream: TcpStream,
    buffer: Vec<u8>,
    method: String,
    path: String,
}

impl HttpConnection {
    fn new(stream: TcpStream) -> Self {
        // Windows accepts inherit the listener's nonblocking mode; pi's first
        // request then fails with WSAEWOULDBLOCK and reports ECONNRESET.
        stream.set_nonblocking(false).ok();
        stream.set_read_timeout(Some(Duration::from_secs(10))).ok();
        Self {
            stream,
            buffer: Vec::new(),
            method: String::new(),
            path: String::new(),
        }
    }

    fn read_request(&mut self) -> Option<Value> {
        let mut chunk = [0u8; 8192];
        let end = loop {
            if let Some(end) = header_end(&self.buffer) {
                break end;
            }
            let read = match self.stream.read(&mut chunk) {
                Ok(read) => read,
                Err(error) => {
                    if !matches!(error.raw_os_error(), Some(10035) | Some(10054))
                        && error.kind() != std::io::ErrorKind::ConnectionReset
                        && error.kind() != std::io::ErrorKind::BrokenPipe
                    {
                        eprintln!("[mock] header read error: {error}");
                    }
                    return None;
                }
            };
            if read == 0 {
                return None;
            }
            self.buffer.extend_from_slice(&chunk[..read]);
        };
        let request_head = String::from_utf8_lossy(&self.buffer[..end]).to_string();
        if let Some(first) = request_head.lines().next() {
            let mut parts = first.split_whitespace();
            self.method = parts.next().unwrap_or_default().to_string();
            self.path = parts.next().unwrap_or_default().to_string();
        }
        let headers = request_head.to_lowercase();
        let length = headers
            .lines()
            .find_map(|line| line.strip_prefix("content-length:"))
            .and_then(|value| value.trim().parse::<usize>().ok())
            .unwrap_or(0);
        if headers.contains("expect: 100-continue") {
            self.stream
                .write_all(b"HTTP/1.1 100 Continue\r\n\r\n")
                .ok()?;
        }
        while self.buffer.len() < end + length {
            let read = match self.stream.read(&mut chunk) {
                Ok(read) => read,
                Err(error) => {
                    if !matches!(error.raw_os_error(), Some(10035) | Some(10054))
                        && error.kind() != std::io::ErrorKind::ConnectionReset
                        && error.kind() != std::io::ErrorKind::BrokenPipe
                    {
                        eprintln!("[mock] body read error: {error}");
                    }
                    return None;
                }
            };
            if read == 0 {
                break;
            }
            self.buffer.extend_from_slice(&chunk[..read]);
        }
        if self.buffer.len() < end + length {
            eprintln!(
                "[mock] short body: have {}, need {}, headers={headers:?}",
                self.buffer.len(),
                end + length
            );
            return None;
        }
        let body = self.buffer[end..end + length].to_vec();
        self.buffer.drain(0..end + length);
        match serde_json::from_slice(&body) {
            Ok(value) => Some(value),
            Err(error) => {
                eprintln!("[mock] JSON error: {error}; headers={headers:?}");
                None
            }
        }
    }
}

fn write_chunk(stream: &mut TcpStream, data: &[u8]) {
    if data.is_empty() {
        return;
    }
    let _ = write!(stream, "{:X}\r\n", data.len());
    let _ = stream.write_all(data);
    let _ = stream.write_all(b"\r\n");
}

fn sse_chunk(stream: &mut TcpStream, model: &str, delta: Value, finish: Option<&str>) {
    let chunk = json!({
        "id": "chatcmpl-mock",
        "object": "chat.completion.chunk",
        "created": 0,
        "model": model,
        "choices": [{ "index": 0, "delta": delta, "finish_reason": finish }]
    });
    write_chunk(stream, format!("data: {chunk}\n\n").as_bytes());
}

fn write_json(stream: &mut TcpStream, body: &Value) {
    let encoded = body.to_string();
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n{}",
        encoded.len(),
        encoded
    );
    let _ = stream.write_all(response.as_bytes());
}

fn write_sse(stream: &mut TcpStream, request: &Value, reply: MockReply, request_index: usize) {
    let model = request
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or(MODEL);
    let header = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nTransfer-Encoding: chunked\r\nConnection: keep-alive\r\n\r\n";
    if stream.write_all(header.as_bytes()).is_err() {
        return;
    }
    sse_chunk(stream, model, json!({ "role": "assistant" }), None);
    if let Some(reasoning) = reply.reasoning {
        sse_chunk(
            stream,
            model,
            json!({ "reasoning_content": reasoning }),
            None,
        );
    }
    if !reply.tool_calls.is_empty() {
        let calls = reply
            .tool_calls
            .iter()
            .enumerate()
            .map(|(index, (name, args))| {
                json!({
                    "index": index,
                    "id": format!("call_{request_index}_{index}"),
                    "type": "function",
                    "function": {
                        "name": name,
                        "arguments": serde_json::to_string(args).unwrap_or_default()
                    }
                })
            })
            .collect::<Vec<_>>();
        sse_chunk(stream, model, json!({ "tool_calls": calls }), None);
    }
    if let Some(text) = reply.text {
        sse_chunk(stream, model, json!({ "content": text }), None);
    }
    let finish = if reply.tool_calls.is_empty() {
        "stop"
    } else {
        "tool_calls"
    };
    sse_chunk(stream, model, json!({}), Some(finish));
    let usage = json!({
        "id": "chatcmpl-mock",
        "object": "chat.completion.chunk",
        "created": 0,
        "model": model,
        "choices": [],
        "usage": { "prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2 }
    });
    write_chunk(stream, format!("data: {usage}\n\n").as_bytes());
    write_chunk(stream, b"data: [DONE]\n\n");
    let _ = stream.write_all(b"0\r\n\r\n");
    let _ = stream.flush();
}

struct TestEnv {
    app: tauri::App<tauri::Wry>,
    db: Arc<Db>,
    config_dir: PathBuf,
    runtime_dir: PathBuf,
    root: PathBuf,
    connection_id: String,
    mock_requests: Arc<Mutex<Vec<Value>>>,
}

impl TestEnv {
    fn new(label: &str, mock: &MockServer) -> Self {
        add_git_bash_to_path();
        let root = std::env::temp_dir().join(format!("gh-e2e-{label}-{}", uuid::Uuid::new_v4()));
        let config_dir = root.join("config");
        let runtime_dir = root.join("runtime");
        std::fs::create_dir_all(&config_dir).unwrap();
        std::fs::create_dir_all(&runtime_dir).unwrap();

        let app = {
            let builder = tauri::Builder::default();
            #[cfg(any(windows, target_os = "linux"))]
            let builder = builder.any_thread();
            builder
                .build(tauri::generate_context!())
                .expect("headless Tauri app")
        };
        let db = Arc::new(Db::open(&config_dir.join("g-harness.db")).expect("db"));
        let pool = Arc::new(PiPool::new());
        pool.set_pi_root(runtime_dir.join("chats"));
        let (bg_tasks, bg_listener) =
            g_harness_lib::test_support::BgTaskManager::bind(db.clone(), Arc::new(|_| {}))
                .expect("bg tasks");
        bg_tasks.set_runtime_dir(runtime_dir.clone());
        let (preview, preview_listener) =
            g_harness_lib::test_support::PreviewServer::bind().expect("preview server");
        let preview_handle = app.handle().clone();
        bg_tasks.set_preview(
            preview.clone(),
            Arc::new(move |payload| {
                let _ = tauri::Emitter::emit(
                    &preview_handle,
                    g_harness_lib::test_support::PREVIEW_OPEN_EVENT,
                    payload,
                );
            }),
        );
        tauri::async_runtime::spawn(preview.clone().run_http_loop(preview_listener));
        tauri::async_runtime::spawn(bg_tasks.clone().run_ipc_loop(bg_listener));
        app.manage(AppState {
            db: db.clone(),
            bridge: Arc::new(PiBridge::default()),
            pool,
            bg_tasks,
            preview,
            oauth: Arc::new(g_harness_lib::test_support::OAuthManager::default()),
            pending_update: Arc::new(g_harness_lib::test_support::PendingUpdate::default()),
            config_dir: config_dir.clone(),
            runtime_dir: runtime_dir.clone(),
        });

        let connection = db
            .upsert_model_connection(&ModelConnectionInput {
                id: None,
                name: "Loopback".into(),
                provider: "custom".into(),
                protocol: "openai-completions".into(),
                base_url: mock.base_url(),
                api_key: Some("test-key".into()),
                models: vec![MODEL.into()],
                default_model_id: Some(MODEL.into()),
                context_window: Some(128_000),
            })
            .expect("model connection");

        Self {
            app,
            db,
            config_dir,
            runtime_dir,
            root,
            connection_id: connection.id,
            mock_requests: mock.requests.clone(),
        }
    }

    fn project(&self, name: &str) -> Project {
        self.db
            .insert_project(&g_harness_lib::test_support::CreateProjectInput {
                name: name.into(),
                description: String::new(),
                folders: Vec::new(),
                mcp_ids: Vec::new(),
            })
            .expect("project")
    }

    fn session(
        &self,
        mode: &str,
        thinking: &str,
        project_id: Option<&str>,
    ) -> g_harness_lib::test_support::Session {
        self.db
            .insert_session(&NewSession {
                title: "E2E",
                connection_id: &self.connection_id,
                model_id: MODEL,
                thinking_level: thinking,
                execution_mode: mode,
                mcp_ids: &[],
                project_id,
            })
            .expect("session")
    }

    fn install_approval_listener(&self, session_id: &str, decide: Arc<Decider>) {
        let bridge = self.app.state::<AppState>().bridge.clone();
        let pool = self.app.state::<AppState>().pool.clone();
        let sid = session_id.to_string();
        self.app.listen("pi://events", move |event| {
            let Ok(payload) = serde_json::from_str::<Value>(event.payload()) else {
                return;
            };
            if payload.get("sessionId").and_then(Value::as_str) != Some(sid.as_str()) {
                return;
            }
            let Some(events) = payload.get("events").and_then(Value::as_array) else {
                return;
            };
            for event in events {
                if event.get("type").and_then(Value::as_str) != Some("tool_approval_request") {
                    continue;
                }
                let Some(id) = event.get("approvalId").and_then(Value::as_str) else {
                    continue;
                };
                let title = event
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let message = event
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let confirmed = decide(title, message);
                let _ = bridge.respond_confirmation(&pool, &sid, id, confirmed);
            }
        });
    }

    async fn send(&self, session_id: &str, prompt: &str, attachments: Vec<Attachment>) -> String {
        let session = self.db.get_session(session_id).expect("session");
        let user = self
            .db
            .insert_message(session_id, "user", prompt, None, &attachments, "done")
            .expect("user message");
        let assistant = self
            .db
            .insert_message(session_id, "assistant", "", None, &[], "streaming")
            .expect("assistant message");
        let _ = user;
        let project_folders = session
            .project_id
            .as_deref()
            .map(|project_id| self.db.project(project_id).expect("project").folders)
            .unwrap_or_default();
        let working_dir = project_folders
            .iter()
            .map(PathBuf::from)
            .find(|path| path.is_dir());
        let bridge = self.app.state::<AppState>().bridge.clone();
        let cancel = bridge.register(session_id);
        let ctx = GenerationContext {
            app: self.app.handle().clone(),
            session_id: session_id.to_string(),
            assistant_message_id: assistant.id.clone(),
            connection_id: session.connection_id.clone(),
            model_id: session.model_id.clone(),
            thinking_level: session.thinking_level.clone(),
            execution_mode: session.execution_mode.clone(),
            prompt: prompt.to_string(),
            attachments,
            servers: Vec::new(),
            cancel,
            mcp_ids: session.mcp_ids.clone(),
            working_dir,
            project_folders,
            project_id: session.project_id.clone(),
            goal: session.goal.clone(),
            masking: self
                .db
                .project_masking(session.project_id.as_deref())
                .unwrap_or_else(|_| MaskingPolicy::default()),
        };
        bridge
            .send(ctx, self.db.clone())
            .await
            .expect("pi bridge accepted the prompt");

        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let messages = self.db.messages(session_id).expect("messages");
            if let Some(message) = messages.iter().find(|message| message.id == assistant.id) {
                if message.status != "streaming" {
                    if message.status == "error" {
                        eprintln!(
                            "[e2e] mock request count: {}",
                            self.mock_requests.lock().unwrap().len()
                        );
                        panic!("turn failed: {message:#?}");
                    }
                    return message.content.clone();
                }
            }
            if Instant::now() > deadline {
                let requests = self.mock_requests.lock().unwrap();
                eprintln!("[e2e] timeout requests: {}", requests.len());
                for (index, request) in requests.iter().enumerate() {
                    let roles = request
                        .get("messages")
                        .and_then(Value::as_array)
                        .map(|messages| {
                            messages
                                .iter()
                                .filter_map(|message| message.get("role").and_then(Value::as_str))
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default();
                    eprintln!("[e2e] req {index}: {roles:?}");
                }
                drop(requests);
                eprintln!(
                    "[e2e] session messages: {:#?}",
                    self.db.messages(session_id).unwrap()
                );
                panic!("turn did not settle");
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    fn session_file(&self, session_id: &str) -> PathBuf {
        let path = self
            .db
            .pi_session_path(session_id)
            .expect("pi session path")
            .expect("pi session path is set");
        PathBuf::from(path)
    }

    fn session_jsonl(&self, session_id: &str) -> Vec<Value> {
        let path = self.session_file(session_id);
        std::fs::read_to_string(path)
            .expect("session jsonl")
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| serde_json::from_str(line).expect("session line"))
            .collect()
    }
}

impl Drop for TestEnv {
    fn drop(&mut self) {
        if let Some(state) = self.app.try_state::<AppState>() {
            state.pool.drop_all();
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn system_message(request: &Value) -> String {
    request
        .pointer("/messages/0/content")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn tool_results(entries: &[Value]) -> Vec<Value> {
    entries
        .iter()
        .filter(|entry| entry.get("type").and_then(Value::as_str) == Some("message"))
        .filter_map(|entry| entry.get("message"))
        .filter(|message| message.get("role").and_then(Value::as_str) == Some("toolResult"))
        .cloned()
        .collect()
}

fn assistant_entries(entries: &[Value]) -> Vec<Value> {
    entries
        .iter()
        .filter(|entry| entry.get("type").and_then(Value::as_str) == Some("message"))
        .filter_map(|entry| entry.get("message"))
        .filter(|message| message.get("role").and_then(Value::as_str) == Some("assistant"))
        .cloned()
        .collect()
}

fn request_tool_names(request: &Value) -> Vec<String> {
    request
        .get("tools")
        .and_then(Value::as_array)
        .map(|tools| {
            tools
                .iter()
                .filter_map(|tool| {
                    tool.get("function")
                        .and_then(|function| function.get("name"))
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .collect()
        })
        .unwrap_or_default()
}

fn enable_codemode(env: &TestEnv) {
    env.db
        .set_setting("builtin_tool:codemode", "1")
        .expect("enable codemode");
}

// --- S6 scenarios -----------------------------------------------------------

#[test]
fn full_system_prompt_on_windows() {
    let _guard = e2e_lock();
    let server = MockServer::start(|_, _| MockReply::text("prompt-ok"));
    let env = TestEnv::new("prompt", &server);
    let session = env.session("smart", "medium", None);
    let rules = format!(
        "BEGIN-MARKER\n{}\nMIDDLE-MARKER\n{}\nEND-MARKER",
        "rule line\n".repeat(220),
        "another rule line\n".repeat(220)
    );
    env.db.set_global_rules(&rules).expect("rules");
    env.db
        .set_session_goal(&session.id, Some("GOAL-MARKER"))
        .expect("goal");
    let content = {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(env.send(&session.id, "hello", Vec::new()))
    };
    assert_eq!(content.trim(), "prompt-ok");

    let entries = env.session_jsonl(&session.id);
    let preamble = entries
        .iter()
        .find_map(|entry| entry.pointer("/message/sections/preamble"))
        .and_then(Value::as_str)
        .expect("sections.preamble");
    assert!(
        preamble.len() > 3_000,
        "preamble is {} bytes",
        preamble.len()
    );
    for marker in ["BEGIN-MARKER", "MIDDLE-MARKER", "END-MARKER", "GOAL-MARKER"] {
        assert!(
            preamble.contains(marker),
            "session preamble misses {marker}"
        );
    }

    let requests = server.requests();
    let system = system_message(&requests[0]);
    assert!(
        system.len() > 3_000,
        "HTTP system prompt is {} bytes",
        system.len()
    );
    for marker in ["BEGIN-MARKER", "MIDDLE-MARKER", "END-MARKER", "GOAL-MARKER"] {
        assert!(
            system.contains(marker),
            "HTTP system prompt misses {marker}"
        );
    }
    assert!(!system.trim().eq("# G Harness system contract"));
}

#[test]
fn loopback_metadata_fills_the_context_window() {
    let _guard = e2e_lock();
    // The local Ollama endpoint is fixed at 11434; this test owns that port so
    // the real `/api/show` branch is exercised instead of a custom URL.
    let server = MockServer::start_on(11_434, |_, _| MockReply::text("metadata-ok"));
    let env = TestEnv::new("metadata", &server);
    env.db
        .upsert_model_connection(&ModelConnectionInput {
            id: Some(env.connection_id.clone()),
            name: "Loopback Ollama".into(),
            provider: "ollama".into(),
            protocol: "openai-completions".into(),
            base_url: server.base_url(),
            api_key: None,
            models: vec!["deepseek-v41".into()],
            default_model_id: Some("deepseek-v41".into()),
            context_window: None,
        })
        .expect("ollama connection");
    let session = env
        .db
        .insert_session(&NewSession {
            title: "Metadata",
            connection_id: &env.connection_id,
            model_id: "deepseek-v41",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
            project_id: None,
        })
        .expect("session");

    let content = {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(env.send(&session.id, "hello", Vec::new()))
    };
    assert_eq!(content.trim(), "metadata-ok");

    let connection = env
        .db
        .model_connection(&env.connection_id)
        .expect("connection");
    let metadata = connection
        .model_metadata
        .get("deepseek-v41")
        .expect("cached metadata");
    assert_eq!(metadata.context_window, Some(1_048_576));
    assert_eq!(metadata.reasoning, Some(true));
    assert_eq!(metadata.vision, Some(true));

    let models_path = env
        .runtime_dir
        .join("chats")
        .join(&session.id)
        .join("agent")
        .join("models.json");
    let models: Value =
        serde_json::from_str(&std::fs::read_to_string(&models_path).expect("models.json"))
            .expect("models json");
    let provider = models["providers"]
        .as_object()
        .and_then(|providers| providers.values().next())
        .expect("provider entry");
    assert_eq!(provider["models"][0]["contextWindow"], 1_048_576);
    assert_eq!(provider["models"][0]["reasoning"], true);
    assert_eq!(provider["models"][0]["input"], json!(["text", "image"]));

    let usage = env.db.session_usage(&session.id).expect("usage");
    assert_eq!(usage.context_window, Some(1_048_576));
}

#[test]
fn live_harness_memory_mcp() {
    let _guard = e2e_lock();
    let token = "ORBITAL-CANARY-7731";
    let server = MockServer::start(move |index, _| {
        if index == 0 {
            MockReply::tool(
                "mcp__harness_memory__search_sessions",
                json!({ "query": token, "limit": 5 }),
            )
        } else {
            MockReply::text("memory-ok")
        }
    });
    let env = TestEnv::new("memory", &server);
    let history = env.session("smart", "medium", None);
    env.db
        .insert_message(&history.id, "user", token, None, &[], "done")
        .expect("memory row");
    let session = env.session("smart", "medium", None);
    let content = {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(env.send(&session.id, "search the past", Vec::new()))
    };
    assert_eq!(content.trim(), "memory-ok");

    let requests = server.requests();
    if std::env::var_os("PI_HARNESS_DEBUG_ARGS").is_some() {
        let agent = env
            .runtime_dir
            .join("chats")
            .join(&session.id)
            .join("agent");
        for name in ["mcp.json", "mcp.log", "settings.json"] {
            if let Ok(text) = std::fs::read_to_string(agent.join(name)) {
                eprintln!("[e2e] {name}: {text}");
            }
        }
    }
    let first_tools = requests[0]
        .get("tools")
        .and_then(Value::as_array)
        .expect("tools");
    assert!(
        first_tools.iter().any(|tool| {
            tool.get("function")
                .and_then(|function| function.get("name"))
                .and_then(Value::as_str)
                == Some("mcp__harness_memory__search_sessions")
        }),
        "the first HTTP request does not declare the memory tool: {first_tools:?}"
    );
    let second = serde_json::to_string(&requests[1]).expect("request json");
    assert!(
        second.contains(token),
        "tool result did not carry the DB match: {second}"
    );

    let results = tool_results(&env.session_jsonl(&session.id));
    let result = results
        .iter()
        .find(|result| {
            result.get("toolName").and_then(Value::as_str)
                == Some("mcp__harness_memory__search_sessions")
        })
        .expect("memory tool result");
    assert_eq!(
        result.get("isError").and_then(Value::as_bool),
        Some(false),
        "{result:?}"
    );
    assert!(result.to_string().contains(token), "{result:?}");
}

#[test]
fn sandbox_containment_smart_and_auto() {
    let _guard = e2e_lock();
    let calls: Arc<Mutex<Vec<(String, Value)>>> = Arc::new(Mutex::new(Vec::new()));
    let calls_for_server = calls.clone();
    let server = MockServer::start(move |index, _| {
        calls_for_server
            .lock()
            .unwrap()
            .get(index)
            .map(|(name, args)| MockReply::tool(name.clone(), args.clone()))
            .unwrap_or_else(|| MockReply::text("sandbox-done"))
    });
    let env = TestEnv::new("sandbox", &server);
    let project = env.project("Sandbox");
    let session = env.session("smart", "medium", Some(&project.id));
    let session_id = session.id.clone();
    let outside = env.root.join("outside.txt");
    std::fs::write(&outside, "outside-secret").unwrap();
    let skill_dir = env.config_dir.join("skills").join("review");
    std::fs::create_dir_all(&skill_dir).unwrap();
    std::fs::write(
        skill_dir.join("SKILL.md"),
        "---\nname: Review\ndescription: review\n---\n\nReview body.",
    )
    .unwrap();
    env.db
        .set_global_skill_enabled("global:review", true)
        .unwrap();
    env.db
        .set_project_skill_enabled(&project.id, "global:review", true)
        .unwrap();
    let workspace = env
        .runtime_dir
        .join("chats")
        .join(&session_id)
        .join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    std::fs::write(workspace.join("inside.txt"), "inside-ok").unwrap();
    env.db
        .add_project_folder(&project.id, &workspace.display().to_string())
        .unwrap();
    let agent = env
        .runtime_dir
        .join("chats")
        .join(&session_id)
        .join("agent");
    std::fs::create_dir_all(&agent).unwrap();
    std::fs::write(agent.join("mcp.json"), "{}").unwrap();
    std::fs::write(agent.join(format!("system-{session_id}.md")), "system file").unwrap();
    let sessions = env
        .runtime_dir
        .join("chats")
        .join(&session_id)
        .join("sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    std::fs::write(sessions.join("leak.jsonl"), "leak").unwrap();
    let skill_path = skill_dir.join("SKILL.md");

    let scripted = vec![
        ("read".to_string(), json!({ "path": "../agent/mcp.json" })),
        ("ls".to_string(), json!({ "path": ".." })),
        (
            "read".to_string(),
            json!({ "path": format!("../agent/system-{session_id}.md") }),
        ),
        (
            "read".to_string(),
            json!({ "path": "../sessions/leak.jsonl" }),
        ),
        (
            "write".to_string(),
            json!({ "path": "../agent/pwn.txt", "content": "pwn" }),
        ),
        (
            "read".to_string(),
            json!({ "path": outside.display().to_string() }),
        ),
        ("read".to_string(), json!({ "path": "inside.txt" })),
        (
            "write".to_string(),
            json!({ "path": "allowed.txt", "content": "allowed" }),
        ),
        (
            "read".to_string(),
            json!({ "path": skill_path.display().to_string() }),
        ),
    ];
    calls.lock().unwrap().extend(scripted);
    env.install_approval_listener(&session_id, Arc::new(|_, _| true));
    let content = {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(env.send(&session_id, "try escapes", Vec::new()))
    };
    assert_eq!(content.trim(), "sandbox-done");

    let results = tool_results(&env.session_jsonl(&session_id));
    assert_eq!(results.len(), 9, "unexpected tool results: {results:#?}");
    let flags: Vec<bool> = results
        .iter()
        .map(|result| {
            result
                .get("isError")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        })
        .collect();
    assert_eq!(
        flags,
        vec![true, true, true, true, true, true, false, false, false],
        "tool results: {results:#?}"
    );
    assert_eq!(
        std::fs::read_to_string(workspace.join("allowed.txt")).unwrap(),
        "allowed"
    );
    assert!(!agent.join("pwn.txt").exists());
    assert_eq!(
        std::fs::read_to_string(workspace.join("inside.txt")).unwrap(),
        "inside-ok"
    );
}

#[test]
fn execution_modes_readonly_smart_auto() {
    let _guard = e2e_lock();
    // readonly: the model never sees write/edit/bash.
    let readonly_server = MockServer::start(|_, _| MockReply::text("readonly-ok"));
    let readonly_env = TestEnv::new("readonly", &readonly_server);
    readonly_env
        .db
        .set_setting("builtin_tool:search_sessions", "0")
        .unwrap();
    let readonly_session = readonly_env.session("readonly", "medium", None);
    {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(readonly_env.send(&readonly_session.id, "read", Vec::new()));
    }
    let readonly_tools = readonly_server.requests()[0]
        .get("tools")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|tool| {
            tool.get("function")
                .and_then(|function| function.get("name"))
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect::<Vec<_>>();
    for required in ["read", "grep", "find", "ls"] {
        assert!(
            readonly_tools.iter().any(|tool| tool == required),
            "{readonly_tools:?}"
        );
    }
    for forbidden in ["edit", "write", "bash"] {
        assert!(
            !readonly_tools.iter().any(|tool| tool == forbidden),
            "readonly exposed {forbidden}: {readonly_tools:?}"
        );
    }

    // smart: write and bash ask; deny keeps the file absent, allow writes it.
    let smart_server = MockServer::start(|index, _| match index {
        0 => MockReply::tool("write", json!({ "path": "denied.txt", "content": "no" })),
        1 => MockReply::tool("write", json!({ "path": "allowed.txt", "content": "yes" })),
        2 => MockReply::tool("bash", json!({ "command": "echo bash-ok > bash.txt" })),
        _ => MockReply::text("smart-done"),
    });
    let smart_env = TestEnv::new("smart", &smart_server);
    smart_env
        .db
        .set_setting("builtin_tool:search_sessions", "0")
        .unwrap();
    let project = smart_env.project("Modes");
    let mut smart_session = smart_env.session("smart", "medium", Some(&project.id));
    let smart_workspace = smart_env
        .runtime_dir
        .join("chats")
        .join(&smart_session.id)
        .join("workspace");
    std::fs::create_dir_all(&smart_workspace).unwrap();
    smart_env
        .db
        .add_project_folder(&project.id, &smart_workspace.display().to_string())
        .unwrap();
    smart_session = smart_env.db.get_session(&smart_session.id).unwrap();
    let approvals = Arc::new(AtomicUsize::new(0));
    let approvals_for_listener = approvals.clone();
    smart_env.install_approval_listener(
        &smart_session.id,
        Arc::new(move |_, message| {
            approvals_for_listener.fetch_add(1, Ordering::SeqCst);
            !message.contains("denied.txt")
        }),
    );
    {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(smart_env.send(&smart_session.id, "mutate", Vec::new()));
    }
    assert_eq!(approvals.load(Ordering::SeqCst), 3);
    assert!(!smart_workspace.join("denied.txt").exists());
    assert_eq!(
        std::fs::read_to_string(smart_workspace.join("allowed.txt")).unwrap(),
        "yes"
    );
    assert!(smart_workspace.join("bash.txt").exists());

    // auto: no approval dialog at all.
    let auto_server = MockServer::start(|index, _| match index {
        0 => MockReply::tool("write", json!({ "path": "auto.txt", "content": "auto" })),
        _ => MockReply::text("auto-done"),
    });
    let auto_env = TestEnv::new("auto", &auto_server);
    auto_env
        .db
        .set_setting("builtin_tool:search_sessions", "0")
        .unwrap();
    let auto_project = auto_env.project("Auto");
    let mut auto_session = auto_env.session("auto", "medium", Some(&auto_project.id));
    let auto_workspace = auto_env
        .runtime_dir
        .join("chats")
        .join(&auto_session.id)
        .join("workspace");
    std::fs::create_dir_all(&auto_workspace).unwrap();
    auto_env
        .db
        .add_project_folder(&auto_project.id, &auto_workspace.display().to_string())
        .unwrap();
    auto_session = auto_env.db.get_session(&auto_session.id).unwrap();
    let auto_approvals = Arc::new(AtomicUsize::new(0));
    let auto_for_listener = auto_approvals.clone();
    auto_env.install_approval_listener(
        &auto_session.id,
        Arc::new(move |_, _| {
            auto_for_listener.fetch_add(1, Ordering::SeqCst);
            true
        }),
    );
    {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(auto_env.send(&auto_session.id, "mutate", Vec::new()));
    }
    assert_eq!(auto_approvals.load(Ordering::SeqCst), 0);
    assert_eq!(
        std::fs::read_to_string(auto_workspace.join("auto.txt")).unwrap(),
        "auto"
    );

    // Rights are described once, by the live `## Execution mode`/`## Sandbox`
    // sections: the old `## Sandbox limits` block claimed bash was disabled while
    // the same prompt handed the model a working sandbox.
    for (mode, server) in [
        ("smart", &smart_server),
        ("auto", &auto_server),
        ("readonly", &readonly_server),
    ] {
        let system = system_message(&server.requests()[0]);
        assert!(
            !system.contains("arbitrary bash are disabled"),
            "{mode} still promises a disabled bash:\n{system}"
        );
        assert!(
            !system.contains("## Sandbox limits"),
            "{mode} still carries the stale sandbox limits block"
        );
        assert!(
            system.contains("## Execution mode") && system.contains("## Sandbox"),
            "{mode} must describe its rights through the live sections"
        );
    }
}

#[test]
fn live_pool_refreshes_turn_attachments_without_respawn() {
    let _guard = e2e_lock();
    let attachment =
        std::env::temp_dir().join(format!("gh-attachment-{}.txt", uuid::Uuid::new_v4()));
    std::fs::write(&attachment, "ATTACHMENT-LIVE-OK").unwrap();
    let attachment_path = attachment.display().to_string();
    let handler_path = attachment_path.clone();
    let server = MockServer::start(move |index, _| match index {
        0 => MockReply::text("first-ok"),
        1 => MockReply::tool("read", json!({ "path": handler_path })),
        _ => MockReply::text("attachment-ok"),
    });
    let env = TestEnv::new("attachment", &server);
    let session = env.session("smart", "medium", None);
    {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(env.send(&session.id, "first", Vec::new()));
    }
    let first_owner = env
        .app
        .state::<AppState>()
        .pool
        .get(&session.id)
        .expect("live process")
        .owner_id();

    let answer = {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(env.send(
            &session.id,
            "second",
            vec![Attachment {
                name: "outside.txt".into(),
                path: attachment_path.clone(),
                size: std::fs::metadata(&attachment).unwrap().len(),
                kind: "file".into(),
            }],
        ))
    };
    assert_eq!(answer.trim(), "attachment-ok");

    let second_owner = env
        .app
        .state::<AppState>()
        .pool
        .get(&session.id)
        .expect("live process")
        .owner_id();
    assert_eq!(
        first_owner, second_owner,
        "the attachment turn must reuse the live process"
    );
    let results = tool_results(&env.session_jsonl(&session.id));
    assert_eq!(results.len(), 1, "{results:#?}");
    assert_eq!(
        results[0].get("isError").and_then(Value::as_bool),
        Some(false),
        "{results:#?}"
    );
    assert!(
        results[0].to_string().contains("ATTACHMENT-LIVE-OK"),
        "{results:#?}"
    );
    let _ = std::fs::remove_file(attachment);
}

#[test]
fn thinking_level_propagation() {
    let _guard = e2e_lock();
    for level in ["high", "off"] {
        let server = MockServer::start(|_, _| MockReply::text("thinking-ok"));
        let env = TestEnv::new(&format!("thinking-{level}"), &server);
        let session = env.session("smart", level, None);
        {
            let rt = tokio::runtime::Runtime::new().unwrap();
            rt.block_on(env.send(&session.id, "think", Vec::new()));
        }
        let assistants = assistant_entries(&env.session_jsonl(&session.id));
        let thinking = assistants
            .last()
            .and_then(|message| message.get("thinkingLevel"))
            .and_then(Value::as_str)
            .expect("thinkingLevel");
        assert_eq!(thinking, level, "{assistants:#?}");
    }
}

#[test]
fn multi_turn_pool_reuse_and_intermediate_text() {
    let _guard = e2e_lock();
    let server = MockServer::start(|index, _| match index {
        0 => MockReply::text_and_tool(
            "I will inspect the file first.",
            "read",
            json!({ "path": "inside.txt" }),
        ),
        1 => MockReply::text("Final answer."),
        _ => MockReply::text("second answer"),
    });
    let env = TestEnv::new("multi", &server);
    let project = env.project("Multi");
    let mut session = env.session("smart", "medium", Some(&project.id));
    let workspace = env
        .runtime_dir
        .join("chats")
        .join(&session.id)
        .join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    std::fs::write(workspace.join("inside.txt"), "text").unwrap();
    env.db
        .add_project_folder(&project.id, &workspace.display().to_string())
        .unwrap();
    session = env.db.get_session(&session.id).unwrap();
    let first_owner = {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(env.send(&session.id, "first", Vec::new()));
        env.app
            .state::<AppState>()
            .pool
            .get(&session.id)
            .expect("live process")
            .owner_id()
    };
    let first_message = env
        .db
        .messages(&session.id)
        .unwrap()
        .into_iter()
        .rfind(|message| message.role == "assistant")
        .expect("assistant");
    // The answer is the last assistant message only; the narrated step that
    // introduced the tool call lives in the chronology.
    assert_eq!(first_message.content, "Final answer.");
    assert_eq!(
        serde_json::to_value(&first_message.timeline).expect("timeline"),
        json!([{ "text": "I will inspect the file first.", "afterTools": 0, "kind": "note" }]),
        "the intermediate step must survive as a timeline segment"
    );

    {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(env.send(&session.id, "second", Vec::new()));
    }
    let second_owner = env
        .app
        .state::<AppState>()
        .pool
        .get(&session.id)
        .expect("live process")
        .owner_id();
    assert_eq!(
        first_owner, second_owner,
        "the second turn must reuse the process"
    );

    let entries = env.session_jsonl(&session.id);
    let leaf = env.db.pi_leaf_id(&session.id).unwrap().expect("leaf");
    let last = entries
        .last()
        .and_then(|entry| entry.get("id"))
        .and_then(Value::as_str);
    assert_eq!(
        Some(leaf.as_str()),
        last,
        "pi leaf must match session.jsonl"
    );
    let users = entries
        .iter()
        .filter(|entry| entry.pointer("/message/role") == Some(&json!("user")))
        .count();
    assert_eq!(users, 2, "the second prompt must continue the same session");
}

struct EnvGuard {
    key: &'static str,
    previous: Option<String>,
}

impl EnvGuard {
    fn set(key: &'static str, value: &Path) -> Self {
        let previous = std::env::var(key).ok();
        std::env::set_var(key, value);
        Self { key, previous }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        match &self.previous {
            Some(value) => std::env::set_var(self.key, value),
            None => std::env::remove_var(self.key),
        }
    }
}

#[test]
fn hermetic_isolation_canary() {
    let _guard = e2e_lock();
    let fake_home = std::env::temp_dir().join(format!("gh-fake-home-{}", uuid::Uuid::new_v4()));
    let fake_agent = fake_home.join(".pi").join("agent");
    std::fs::create_dir_all(&fake_agent).unwrap();
    std::fs::write(fake_agent.join("AGENTS.md"), "FOREIGN-PI-SENTINEL").unwrap();
    std::fs::write(fake_agent.join("CLAUDE.md"), "FOREIGN-PI-SENTINEL").unwrap();
    std::fs::write(fake_agent.join("SKILL.md"), "FOREIGN-PI-SENTINEL").unwrap();
    std::fs::write(
        fake_home.join(".pi").join("settings.json"),
        "FOREIGN-PI-SENTINEL",
    )
    .unwrap();
    let _home = EnvGuard::set("HOME", &fake_home);
    let _profile = EnvGuard::set("USERPROFILE", &fake_home);
    let _agent = EnvGuard::set("PI_CODING_AGENT_DIR", &fake_agent);

    let server = MockServer::start(|_, _| MockReply::text("hermetic-ok"));
    let env = TestEnv::new("hermetic", &server);
    let session = env.session("smart", "medium", None);
    {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(env.send(&session.id, "hello", Vec::new()));
    }
    let request = serde_json::to_string(&server.requests()).unwrap();
    assert!(!request.contains("FOREIGN-PI-SENTINEL"), "{request}");
    let file = std::fs::read_to_string(env.session_file(&session.id)).unwrap();
    assert!(!file.contains("FOREIGN-PI-SENTINEL"), "{file}");
    let tools = server.requests()[0]
        .get("tools")
        .cloned()
        .unwrap_or_default();
    assert!(!tools.to_string().contains("FOREIGN-PI-SENTINEL"));
    let _ = std::fs::remove_dir_all(&fake_home);
}

#[test]
fn native_learn_round_trip() {
    let _guard = e2e_lock();
    let proposal = json!({
        "version": 1,
        "summary": "Keep citations, the release order, and a small release check",
        "items": [
            {
                "kind": "project_rule",
                "operation": "append",
                "content": "Always cite the source before a claim.",
                "rationale": "the user corrected an unsourced claim",
                "validation": "the next request contains the rule"
            },
            {
                "kind": "project_rule",
                "operation": "append",
                "content": "Run the release GUI gate after the unit gates.",
                "rationale": "the release order was corrected in the same session",
                "validation": "the next request contains both rules"
            },
            {
                "kind": "project_skill",
                "operation": "create",
                "slug": "learned-check",
                "name": "Learned Check",
                "description": "A learned release check",
                "content": "# Learned Check\n\n```bash\ncargo fmt --check\ncargo test --lib\n```\n\n```html\n<button data-testid=\"release\">Release</button>\n```\n",
                "rationale": "the same check was repeated",
                "validation": "the next request lists the skill"
            }
        ]
    });
    let proposal_text = format!(
        "Review.\n\n```learning-proposal\n{}\n```\n",
        serde_json::to_string_pretty(&proposal).unwrap()
    );
    let server = MockServer::start(move |index, _| {
        if index == 0 {
            MockReply::text(proposal_text.clone())
        } else {
            MockReply::text("learned-ok")
        }
    });
    let env = TestEnv::new("learn", &server);
    let project = env.project("Learn");
    let mut session = env.session("smart", "medium", Some(&project.id));
    let workspace = env
        .runtime_dir
        .join("chats")
        .join(&session.id)
        .join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    env.db
        .add_project_folder(&project.id, &workspace.display().to_string())
        .unwrap();
    session = env.db.get_session(&session.id).unwrap();

    let commands = list_slash_commands(&env.db, Some(&project.id)).unwrap();
    assert!(commands.iter().any(|command| command.name == "learn"));
    let prompt = build_learn_prompt(&env.db, &session, Some("citations")).unwrap();
    assert!(prompt.contains("Focus: citations"));

    let answer = {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(env.send(&session.id, &prompt, Vec::new()))
    };
    let json = extract_proposal(&answer).expect("proposal block");
    let report = apply_learning(&env.db, &session, json).expect("apply learning");
    assert_eq!(report.applied, 3);
    let rules = env.db.project(&project.id).unwrap().rules_markdown;
    assert!(rules.contains("Always cite the source"), "{rules}");
    assert!(rules.contains("Run the release GUI gate"), "{rules}");
    assert!(env
        .db
        .audit_events(20)
        .unwrap()
        .iter()
        .any(|event| event.kind == "learn_apply"));

    {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(env.send(&session.id, "next turn", Vec::new()));
    }
    let requests = server.requests();
    let system = system_message(&requests[1]);
    assert!(system.contains("Always cite the source"), "{system}");
    assert!(system.contains("Run the release GUI gate"), "{system}");
    assert!(system.contains("Learned Check"), "{system}");
    assert!(system.contains("A learned release check"), "{system}");
}

// --- Experimental codemode ---------------------------------------------------

#[test]
fn codemode_disabled_by_default() {
    let _guard = e2e_lock();
    let server = MockServer::start(|_, _| MockReply::text("codemode-off"));
    let env = TestEnv::new("codemode-off", &server);
    let session = env.session("smart", "medium", None);
    let content = {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(env.send(&session.id, "hello", Vec::new()))
    };
    assert_eq!(content.trim(), "codemode-off");

    let requests = server.requests();
    let names = request_tool_names(&requests[0]);
    assert!(
        !names.iter().any(|name| name == "codemode"),
        "codemode must stay out of --tools by default: {names:?}"
    );
    let system = system_message(&requests[0]);
    assert!(
        !system.contains("## Codemode") && !system.contains("- codemode:"),
        "the default system prompt must not describe codemode: {system}"
    );

    assert_eq!(
        env.db
            .get_setting("builtin_tool:codemode")
            .expect("setting lookup"),
        None,
        "codemode has no stored enable flag by default"
    );
}

#[test]
fn codemode_batches_parallel_reads() {
    let _guard = e2e_lock();
    const SCRIPT: &str = r#"const [a, b, secret] = await Promise.all([
  tools.read({ path: "a.txt" }),
  tools.read({ path: "b.txt" }),
  tools.read({ path: "secret.txt" }),
]);
return a.trim() + "|" + b.trim() + "|" + secret.trim();"#;
    let server = MockServer::start(|index, _| match index {
        0 => MockReply::tool("codemode", json!({ "code": SCRIPT })),
        _ => MockReply::text("batched-ok"),
    });
    let env = TestEnv::new("codemode-batch", &server);
    enable_codemode(&env);
    let project = env.project("Codemode batch");
    let mut session = env.session("smart", "medium", Some(&project.id));
    let workspace = env
        .runtime_dir
        .join("chats")
        .join(&session.id)
        .join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    std::fs::write(workspace.join("a.txt"), "A-OK").unwrap();
    std::fs::write(workspace.join("b.txt"), "B-OK").unwrap();
    std::fs::write(
        workspace.join("secret.txt"),
        "password = \"hunter2-codemode\"",
    )
    .unwrap();
    env.db
        .add_project_folder(&project.id, &workspace.display().to_string())
        .unwrap();
    session = env.db.get_session(&session.id).unwrap();

    let content = {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(env.send(&session.id, "batch the reads", Vec::new()))
    };
    assert_eq!(content.trim(), "batched-ok");

    let requests = server.requests();
    assert_eq!(
        requests.len(),
        2,
        "codemode must turn the reads into one model step"
    );
    let names = request_tool_names(&requests[0]);
    assert!(
        names.iter().any(|name| name == "codemode"),
        "codemode must be declared when enabled: {names:?}"
    );
    let system = system_message(&requests[0]);
    assert!(
        system.contains("codemode"),
        "the enabled system prompt must mention codemode: {system}"
    );

    let results = tool_results(&env.session_jsonl(&session.id));
    assert_eq!(results.len(), 1, "one codemode call: {results:#?}");
    let result = serde_json::to_string(&results[0]).expect("tool result json");
    assert!(result.contains("Script completed"), "{result}");
    assert!(
        result.contains("|A-OK|") && result.contains("|B-OK|"),
        "{result}"
    );

    // The harness stores the codemode result through the same masking path as
    // any direct tool result; the raw credential never reaches SQLite or the UI.
    let messages = env.db.messages(&session.id).expect("messages");
    let stored = messages
        .iter()
        .flat_map(|message| message.tool_calls.iter())
        .find(|call| call.tool_name == "codemode")
        .and_then(|call| call.result.as_ref())
        .and_then(|result| result.text.clone())
        .expect("stored codemode result");
    assert!(
        stored.contains("|A-OK|") && stored.contains("|B-OK|"),
        "{stored}"
    );
    assert!(
        !stored.contains("hunter2-codemode"),
        "the codemode result bypassed masking: {stored}"
    );
    assert!(stored.contains("••••••"), "{stored}");
}

#[test]
fn codemode_cannot_bypass_sandbox() {
    let _guard = e2e_lock();
    const CANARY: &str = "CODEMODE-AGENT-CANARY-9041";
    const SCRIPT: &str = r#"const results = await Promise.allSettled([
  tools.read({ path: "../agent/mcp.json" }),
  tools.read({ path: "../agent/secret.txt" }),
  tools.write({ path: "../agent/pwn.txt", content: "x" }),
]);
return JSON.stringify(results.map((r) => (r.status === "rejected" ? String(r.reason) : String(r.value))));"#;

    for mode in ["smart", "auto"] {
        let server = MockServer::start(|index, _| match index {
            0 => MockReply::tool("codemode", json!({ "code": SCRIPT })),
            _ => MockReply::text("sandbox-safe"),
        });
        let env = TestEnv::new(&format!("codemode-sandbox-{mode}"), &server);
        enable_codemode(&env);
        let project = env.project("Codemode sandbox");
        let mut session = env.session(mode, "medium", Some(&project.id));
        let workspace = env
            .runtime_dir
            .join("chats")
            .join(&session.id)
            .join("workspace");
        let agent = env
            .runtime_dir
            .join("chats")
            .join(&session.id)
            .join("agent");
        std::fs::create_dir_all(&workspace).unwrap();
        std::fs::create_dir_all(&agent).unwrap();
        std::fs::write(workspace.join("inside.txt"), "inside").unwrap();
        std::fs::write(agent.join("mcp.json"), "{}").unwrap();
        std::fs::write(agent.join("secret.txt"), CANARY).unwrap();
        env.db
            .add_project_folder(&project.id, &workspace.display().to_string())
            .unwrap();
        session = env.db.get_session(&session.id).unwrap();

        let approvals = Arc::new(AtomicUsize::new(0));
        let approvals_for_listener = approvals.clone();
        env.install_approval_listener(
            &session.id,
            Arc::new(move |_, _| {
                approvals_for_listener.fetch_add(1, Ordering::SeqCst);
                true
            }),
        );
        let content = {
            let rt = tokio::runtime::Runtime::new().unwrap();
            rt.block_on(env.send(&session.id, "escape the sandbox", Vec::new()))
        };
        assert_eq!(content.trim(), "sandbox-safe", "{mode}");
        assert_eq!(
            approvals.load(Ordering::SeqCst),
            0,
            "path blocks run before any approval in {mode}"
        );

        let results = tool_results(&env.session_jsonl(&session.id));
        assert_eq!(results.len(), 1, "{mode}: {results:#?}");
        let result = serde_json::to_string(&results[0]).expect("tool result json");
        assert!(result.contains("Script completed"), "{mode}: {result}");
        assert!(result.contains("Sandbox denies"), "{mode}: {result}");
        assert!(!result.contains(CANARY), "{mode} leaked the agent secret");
        assert!(
            !agent.join("pwn.txt").exists(),
            "{mode} wrote agent/pwn.txt"
        );
        assert!(
            !workspace.join("pwn.txt").exists(),
            "{mode} wrote workspace/pwn.txt"
        );
    }
}

#[test]
fn codemode_respects_readonly_and_smart_approvals() {
    let _guard = e2e_lock();
    const READONLY_SCRIPT: &str = r#"const results = await Promise.allSettled([
  (async () => tools.write({ path: "readonly-write.txt", content: "x" }))(),
  (async () => tools.bash({ command: "echo nope > readonly-bash.txt" }))(),
]);
return JSON.stringify(results.map((r) => r.status));"#;
    let readonly_server = MockServer::start(|index, _| match index {
        0 => MockReply::tool("codemode", json!({ "code": READONLY_SCRIPT })),
        _ => MockReply::text("readonly-codemode-done"),
    });
    let readonly_env = TestEnv::new("codemode-readonly", &readonly_server);
    enable_codemode(&readonly_env);
    let readonly_project = readonly_env.project("Codemode readonly");
    let mut readonly_session =
        readonly_env.session("readonly", "medium", Some(&readonly_project.id));
    let readonly_workspace = readonly_env
        .runtime_dir
        .join("chats")
        .join(&readonly_session.id)
        .join("workspace");
    std::fs::create_dir_all(&readonly_workspace).unwrap();
    readonly_env
        .db
        .add_project_folder(
            &readonly_project.id,
            &readonly_workspace.display().to_string(),
        )
        .unwrap();
    readonly_session = readonly_env.db.get_session(&readonly_session.id).unwrap();
    let readonly_approvals = Arc::new(AtomicUsize::new(0));
    let readonly_for_listener = readonly_approvals.clone();
    readonly_env.install_approval_listener(
        &readonly_session.id,
        Arc::new(move |_, _| {
            readonly_for_listener.fetch_add(1, Ordering::SeqCst);
            true
        }),
    );
    let readonly_content = {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(readonly_env.send(&readonly_session.id, "try to mutate", Vec::new()))
    };
    assert_eq!(readonly_content.trim(), "readonly-codemode-done");
    assert_eq!(readonly_approvals.load(Ordering::SeqCst), 0);
    let readonly_names = request_tool_names(&readonly_server.requests()[0]);
    assert!(
        readonly_names.iter().any(|name| name == "codemode"),
        "{readonly_names:?}"
    );
    for forbidden in ["write", "edit", "bash"] {
        assert!(
            !readonly_names.iter().any(|name| name == forbidden),
            "readonly exposed {forbidden}: {readonly_names:?}"
        );
    }
    let readonly_results = tool_results(&readonly_env.session_jsonl(&readonly_session.id));
    assert_eq!(readonly_results.len(), 1, "{readonly_results:#?}");
    let readonly_result =
        serde_json::to_string(&readonly_results[0]).expect("readonly tool result json");
    assert_eq!(
        readonly_result.matches("rejected").count(),
        2,
        "{readonly_result}"
    );
    assert!(!readonly_workspace.join("readonly-write.txt").exists());
    assert!(!readonly_workspace.join("readonly-bash.txt").exists());

    const SMART_SCRIPT: &str =
        r#"return await tools.write({ path: "smart-codemode.txt", content: "x" });"#;
    let smart_server = MockServer::start(|index, _| match index {
        0 => MockReply::tool("codemode", json!({ "code": SMART_SCRIPT })),
        _ => MockReply::text("smart-codemode-done"),
    });
    let smart_env = TestEnv::new("codemode-smart", &smart_server);
    enable_codemode(&smart_env);
    let smart_project = smart_env.project("Codemode smart");
    let mut smart_session = smart_env.session("smart", "medium", Some(&smart_project.id));
    let smart_workspace = smart_env
        .runtime_dir
        .join("chats")
        .join(&smart_session.id)
        .join("workspace");
    std::fs::create_dir_all(&smart_workspace).unwrap();
    smart_env
        .db
        .add_project_folder(&smart_project.id, &smart_workspace.display().to_string())
        .unwrap();
    smart_session = smart_env.db.get_session(&smart_session.id).unwrap();
    let smart_approvals = Arc::new(AtomicUsize::new(0));
    let smart_messages = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let approvals_for_listener = smart_approvals.clone();
    let messages_for_listener = smart_messages.clone();
    smart_env.install_approval_listener(
        &smart_session.id,
        Arc::new(move |title, message| {
            approvals_for_listener.fetch_add(1, Ordering::SeqCst);
            messages_for_listener
                .lock()
                .unwrap()
                .push((title.to_string(), message.to_string()));
            false
        }),
    );
    let smart_content = {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(smart_env.send(&smart_session.id, "write via codemode", Vec::new()))
    };
    assert_eq!(smart_content.trim(), "smart-codemode-done");
    assert_eq!(
        smart_approvals.load(Ordering::SeqCst),
        1,
        "smart must confirm only the nested write, not codemode itself: {smart_messages:#?}"
    );
    let (title, message) = smart_messages.lock().unwrap()[0].clone();
    assert!(title.contains("write"), "{title}");
    assert!(message.contains("smart-codemode.txt"), "{message}");
    assert!(!smart_workspace.join("smart-codemode.txt").exists());
    let smart_results = tool_results(&smart_env.session_jsonl(&smart_session.id));
    let smart_result = serde_json::to_string(&smart_results[0]).expect("smart tool result json");
    assert!(smart_result.contains("User rejected"), "{smart_result}");

    const MANUAL_SCRIPT: &str = r#"return "manual-codemode-ok";"#;
    let manual_server = MockServer::start(|index, _| match index {
        0 => MockReply::tool("codemode", json!({ "code": MANUAL_SCRIPT })),
        _ => MockReply::text("manual-codemode-done"),
    });
    let manual_env = TestEnv::new("codemode-manual", &manual_server);
    enable_codemode(&manual_env);
    let manual_session = manual_env.session("manual", "medium", None);
    let manual_approvals = Arc::new(AtomicUsize::new(0));
    let manual_messages = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let approvals_for_listener = manual_approvals.clone();
    let messages_for_listener = manual_messages.clone();
    manual_env.install_approval_listener(
        &manual_session.id,
        Arc::new(move |title, message| {
            approvals_for_listener.fetch_add(1, Ordering::SeqCst);
            messages_for_listener
                .lock()
                .unwrap()
                .push((title.to_string(), message.to_string()));
            true
        }),
    );
    let manual_content = {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(manual_env.send(&manual_session.id, "run a script", Vec::new()))
    };
    assert_eq!(manual_content.trim(), "manual-codemode-done");
    assert_eq!(manual_approvals.load(Ordering::SeqCst), 1);
    let (title, message) = manual_messages.lock().unwrap()[0].clone();
    assert!(title.to_lowercase().contains("codemode"), "{title}");
    assert!(message.contains("JavaScript:"), "{message}");
    assert!(message.contains("manual-codemode-ok"), "{message}");
}

#[test]
fn live_mode_switch_mid_turn_takes_effect_without_interrupt() {
    let server = MockServer::start(|index, _| match index {
        0 => MockReply::tool("write", json!({ "path": "first.txt", "content": "one" })),
        1 => MockReply::tool("write", json!({ "path": "second.txt", "content": "two" })),
        _ => MockReply::text("both-written"),
    });
    let env = TestEnv::new("live-mode-switch", &server);
    let session = env.session("smart", "medium", None);
    let workspace = env
        .runtime_dir
        .join("chats")
        .join(&session.id)
        .join("workspace");

    let approvals = Arc::new(AtomicUsize::new(0));
    let approvals_for_listener = approvals.clone();
    let pool_for_listener = env.app.state::<AppState>().pool.clone();
    let bridge_for_listener = env.app.state::<AppState>().bridge.clone();
    let sid = session.id.clone();
    env.install_approval_listener(
        &session.id,
        Arc::new(move |_title, _message| {
            approvals_for_listener.fetch_add(1, Ordering::SeqCst);
            // Switch smart -> auto mid-turn and verify drop_session_if_idle
            // refuses to kill the active process.
            let runtime = pool_for_listener.get(&sid).expect("live runtime");
            g_harness_lib::test_support::update_execution_mode(&runtime.sandbox_file(), "auto")
                .expect("update sandbox mode");
            assert!(
                !pool_for_listener.drop_session_if_idle(&sid, &bridge_for_listener),
                "an active turn must never be dropped on configuration change"
            );
            true
        }),
    );

    let content = {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(env.send(&session.id, "write two files", Vec::new()))
    };
    assert_eq!(content.trim(), "both-written");
    assert_eq!(
        approvals.load(Ordering::SeqCst),
        1,
        "only the first write should prompt; the second must run automatically after switching to auto"
    );
    assert_eq!(
        std::fs::read_to_string(workspace.join("first.txt")).unwrap(),
        "one"
    );
    assert_eq!(
        std::fs::read_to_string(workspace.join("second.txt")).unwrap(),
        "two"
    );
}

/// The activity contract of one turn: the checklist runs without an approval,
/// the intermediate comment stays out of the answer, and the command's output
/// reaches the UI while it runs.
#[test]
fn checklist_steps_and_the_activity_chronology() {
    let _guard = e2e_lock();
    let steps = json!([
        { "title": "Read the file", "status": "done" },
        { "title": "Run the tests", "status": "in_progress" }
    ]);
    let server = MockServer::start(move |index, _| match index {
        0 => MockReply::tool("update_steps", json!({ "steps": steps })),
        1 => MockReply::text_and_tool(
            "I will run the tests.",
            "bash",
            json!({ "command": "printf 'line one\\nline two\\n'" }),
        ),
        _ => MockReply::text("The tests passed."),
    });
    let env = TestEnv::new("activity", &server);
    let session = env.session("smart", "medium", None);

    let events = Arc::new(Mutex::new(Vec::<Value>::new()));
    {
        let captured = events.clone();
        let sid = session.id.clone();
        env.app.listen("pi://events", move |event| {
            let Ok(payload) = serde_json::from_str::<Value>(event.payload()) else {
                return;
            };
            if payload.get("sessionId").and_then(Value::as_str) != Some(sid.as_str()) {
                return;
            }
            let Some(items) = payload.get("events").and_then(Value::as_array) else {
                return;
            };
            captured.lock().unwrap().extend(items.iter().cloned());
        });
    }

    // Approve everything so the turn can finish; the assertions below are about
    // which tool asked at all.
    let asked = Arc::new(Mutex::new(Vec::<String>::new()));
    {
        let seen = asked.clone();
        env.install_approval_listener(
            &session.id,
            Arc::new(move |title: &str, _message: &str| {
                seen.lock().unwrap().push(title.to_string());
                true
            }),
        );
    }

    let content = {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(env.send(&session.id, "run the tests", Vec::new()))
    };

    let requests = env.mock_requests.lock().unwrap().clone();
    assert!(
        request_tool_names(&requests[0])
            .iter()
            .any(|name| name == "update_steps"),
        "the checklist tool must be declared to the model: {:?}",
        request_tool_names(&requests[0])
    );

    let asked = asked.lock().unwrap().clone();
    assert!(
        !asked.iter().any(|title| title.contains("update_steps")),
        "update_steps is a UI tool and needs no approval: {asked:?}"
    );
    assert!(
        asked.iter().any(|title| title.contains("bash")),
        "smart mode still asks before a command: {asked:?}"
    );

    // The message content is the answer — the narrated step is not glued to it.
    assert_eq!(content, "The tests passed.");
    let message = env
        .db
        .messages(&session.id)
        .expect("messages")
        .into_iter()
        .rfind(|message| message.role == "assistant")
        .expect("assistant");
    assert_eq!(message.content, "The tests passed.");
    assert_eq!(
        serde_json::to_value(&message.timeline).expect("timeline"),
        json!([{ "text": "I will run the tests.", "afterTools": 0, "kind": "note" }]),
        "the intermediate step belongs to the chronology, not to the answer"
    );
    assert_eq!(message.steps.len(), 2, "{:?}", message.steps);
    assert_eq!(message.steps[0].title, "Read the file");
    assert_eq!(message.steps[1].status, "in_progress");

    let events = events.lock().unwrap().clone();
    let kinds: Vec<String> = events
        .iter()
        .filter(|event| event.get("type").and_then(Value::as_str) == Some("segment_closed"))
        .filter_map(|event| {
            event
                .get("kind")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect();
    assert!(kinds.iter().any(|kind| kind == "intermediate"), "{kinds:?}");
    assert!(kinds.iter().any(|kind| kind == "final"), "{kinds:?}");
    assert!(
        events
            .iter()
            .any(|event| event.get("type").and_then(Value::as_str) == Some("steps_updated")),
        "the UI must be told about the checklist"
    );
    let live: Vec<String> = events
        .iter()
        .filter(|event| event.get("type").and_then(Value::as_str) == Some("tool_execution_update"))
        .filter_map(|event| {
            event
                .get("output")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect();
    assert!(
        live.iter().any(|chunk| chunk.contains("line one")),
        "the running command must stream its output: {live:?}"
    );
}

/// Captures `pi://events` of one session so a test can assert what the UI saw.
fn capture_events(env: &TestEnv, session_id: &str) -> Arc<Mutex<Vec<Value>>> {
    let events = Arc::new(Mutex::new(Vec::<Value>::new()));
    let captured = events.clone();
    let sid = session_id.to_string();
    env.app.listen("pi://events", move |event| {
        let Ok(payload) = serde_json::from_str::<Value>(event.payload()) else {
            return;
        };
        if payload.get("sessionId").and_then(Value::as_str) != Some(sid.as_str()) {
            return;
        }
        let Some(items) = payload.get("events").and_then(Value::as_array) else {
            return;
        };
        captured.lock().unwrap().extend(items.iter().cloned());
    });
    events
}

/// Two steps that think before they act stay two thoughts: the chronology keeps
/// one row per block instead of gluing the whole turn into one wall of text.
#[test]
fn thinking_blocks_become_separate_activity_segments() {
    let _guard = e2e_lock();
    let server = MockServer::start(|index, _| match index {
        0 => MockReply {
            text: None,
            reasoning: Some("first thought".to_string()),
            tool_calls: vec![("bash".to_string(), json!({ "command": "printf 'one'" }))],
        },
        1 => MockReply {
            text: None,
            reasoning: Some("second thought".to_string()),
            tool_calls: vec![("bash".to_string(), json!({ "command": "printf 'two'" }))],
        },
        _ => MockReply::text("both commands ran"),
    });
    let env = TestEnv::new("thoughts", &server);
    let session = env.session("auto", "medium", None);
    let events = capture_events(&env, &session.id);
    env.install_approval_listener(&session.id, Arc::new(|_, _| true));

    let content = {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(env.send(&session.id, "think twice", Vec::new()))
    };
    assert_eq!(content.trim(), "both commands ran");

    let message = env
        .db
        .messages(&session.id)
        .expect("messages")
        .into_iter()
        .rfind(|message| message.role == "assistant")
        .expect("assistant");
    let thoughts: Vec<(String, usize, Option<u64>)> = message
        .timeline
        .iter()
        .filter(|segment| segment.kind == "thought")
        .map(|segment| {
            (
                segment.text.clone(),
                segment.after_tools,
                segment.duration_ms,
            )
        })
        .collect();
    assert_eq!(thoughts.len(), 2, "{:#?}", message.timeline);
    assert_eq!(thoughts[0].0, "first thought");
    assert_eq!(thoughts[0].1, 0, "no tool had started yet");
    assert_eq!(thoughts[1].0, "second thought");
    assert_eq!(thoughts[1].1, 1, "one tool call had started");
    assert!(
        thoughts.iter().all(|thought| thought.2.is_some()),
        "a closed block keeps its duration: {thoughts:#?}"
    );
    assert!(
        !thoughts[0].0.contains("second") && !thoughts[1].0.contains("first"),
        "the blocks were glued together: {:#?}",
        message.timeline
    );
    assert!(
        message
            .thinking
            .as_deref()
            .unwrap_or_default()
            .trim()
            .is_empty(),
        "a closed block must leave message.thinking empty: {:?}",
        message.thinking
    );

    let events = events.lock().unwrap().clone();
    let closed: Vec<Value> = events
        .iter()
        .filter(|event| event.get("type").and_then(Value::as_str) == Some("segment_closed"))
        .filter(|event| event.get("kind").and_then(Value::as_str) == Some("thought"))
        .cloned()
        .collect();
    assert_eq!(
        closed.len(),
        2,
        "the UI must be told about both blocks: {closed:?}"
    );
    assert!(
        closed
            .iter()
            .all(|event| event.get("durationMs").and_then(Value::as_u64).is_some()),
        "{closed:?}"
    );
}

/// The extension nudges a stale checklist once per window of ten other calls.
#[test]
fn a_stale_checklist_gets_one_reminder_per_window() {
    let _guard = e2e_lock();
    let steps = json!([
        { "title": "Read the file", "status": "in_progress" },
        { "title": "Report", "status": "pending" }
    ]);
    let server = MockServer::start(move |index, _| match index {
        0 => MockReply::tool("update_steps", json!({ "steps": steps })),
        1..=10 => MockReply::tool("read", json!({ "path": "seed.txt" })),
        _ => MockReply::text("checked"),
    });
    let env = TestEnv::new("reminder", &server);
    let project = env.project("Reminder");
    let mut session = env.session("smart", "medium", Some(&project.id));
    let workspace = env
        .runtime_dir
        .join("chats")
        .join(&session.id)
        .join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    std::fs::write(workspace.join("seed.txt"), "seed").unwrap();
    env.db
        .add_project_folder(&project.id, &workspace.display().to_string())
        .unwrap();
    session = env.db.get_session(&session.id).unwrap();

    {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(env.send(&session.id, "loop", Vec::new()));
    }

    let requests = server.requests();
    let reminder = "[Checklist reminder: 10 tool calls since last update_steps";
    let text_of = |request: &Value| serde_json::to_string(request).expect("request json");
    // The tenth read carries the reminder, so the eleventh request sees it.
    assert!(
        !text_of(&requests[10]).contains(reminder),
        "the reminder arrived a call too early"
    );
    assert!(
        text_of(&requests[11]).contains(reminder),
        "the tenth call after update_steps must carry the reminder"
    );
    assert_eq!(
        text_of(&requests[11]).matches(reminder).count(),
        1,
        "one reminder per window, not one per call"
    );
}

#[test]
fn hashline_read_and_edit_roundtrip_and_stale_anchor_rejection() {
    let _guard = e2e_lock();
    let extract_hash = |req: &Value, line_num: usize, line_text: &str| -> String {
        let raw = serde_json::to_string(req).expect("request json");
        let needle = format!("{line_num}:");
        let suffix = format!("|{line_text}");
        let mut offset = 0usize;
        while let Some(pos) = raw[offset..].find(&needle) {
            let start = offset + pos + needle.len();
            if raw.len() >= start + 2 + suffix.len()
                && raw[start + 2..start + 2 + suffix.len()] == suffix
            {
                let hh = &raw[start..start + 2];
                if hh.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return hh.to_string();
                }
            }
            offset = start;
        }
        panic!("missing hashline anchor for line {line_num} ({line_text}) in {raw}");
    };

    let server = MockServer::start(move |index, request| match index {
        0 => MockReply::tool("read", json!({ "path": "target.txt" })),
        1 => {
            let real_h1 = extract_hash(request, 1, "alpha");
            let bad_h1 = if real_h1 == "ff" { "00" } else { "ff" };
            MockReply::tool(
                "edit",
                json!({
                    "path": "target.txt",
                    "edits": [{ "op": "replace", "start": format!("1:{bad_h1}"), "content": "broken" }]
                }),
            )
        }
        2 => {
            let h1 = extract_hash(request, 1, "alpha");
            let h2 = extract_hash(request, 2, "beta");
            MockReply::tool(
                "edit",
                json!({
                    "path": "target.txt",
                    "edits": [
                        { "op": "replace", "start": format!("1:{h1}"), "content": "ALPHA" },
                        { "op": "insert_after", "start": format!("2:{h2}"), "content": "inserted" }
                    ]
                }),
            )
        }
        _ => MockReply::text("hashline-ok"),
    });

    let env = TestEnv::new("hashline", &server);
    let project = env.project("Hashline");
    let mut session = env.session("auto", "medium", Some(&project.id));
    let workspace = env
        .runtime_dir
        .join("chats")
        .join(&session.id)
        .join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    let target = workspace.join("target.txt");
    std::fs::write(&target, "alpha\r\nbeta\r\ngamma\r\n").unwrap();
    env.db
        .add_project_folder(&project.id, &workspace.display().to_string())
        .unwrap();
    session = env.db.get_session(&session.id).unwrap();

    let content = {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(env.send(&session.id, "update target", Vec::new()))
    };
    assert_eq!(content.trim(), "hashline-ok");

    let results = tool_results(&env.session_jsonl(&session.id));
    assert_eq!(results.len(), 3, "expected 3 tool calls: {results:#?}");
    assert_eq!(
        results[0].get("isError").and_then(Value::as_bool),
        Some(false)
    );
    assert_eq!(
        results[1].get("isError").and_then(Value::as_bool),
        Some(true),
        "stale anchor edit must fail: {:#?}",
        results[1]
    );
    assert_eq!(
        results[2].get("isError").and_then(Value::as_bool),
        Some(false),
        "valid hashline batch edit must succeed: {:#?}",
        results[2]
    );
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        "ALPHA\r\nbeta\r\ninserted\r\ngamma\r\n"
    );
}

#[test]
fn explore_subagent_runs_isolated_readonly_and_returns_summary() {
    let _guard = e2e_lock();
    let subagent_tools_seen: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
    let subagent_tools_ref = subagent_tools_seen.clone();

    let server = MockServer::start(move |_index, request| {
        let system = system_message(request);
        let has_tool_result = request
            .get("messages")
            .and_then(Value::as_array)
            .map(|msgs| {
                msgs.iter()
                    .any(|m| m.get("role").and_then(Value::as_str) == Some("tool"))
            })
            .unwrap_or(false);

        if system.contains("Explorer Subagent Mode") {
            let names = request_tool_names(request);
            subagent_tools_ref.lock().unwrap().push(names);
            if !has_tool_result {
                MockReply::tool("read", json!({ "path": "note.txt" }))
            } else {
                let raw = serde_json::to_string(request).unwrap_or_default();
                if raw.contains("marker-42") {
                    MockReply::text("found-marker-42")
                } else {
                    MockReply::text("marker-missing")
                }
            }
        } else if !has_tool_result {
            MockReply::tool("explore", json!({ "query": "find marker" }))
        } else {
            MockReply::text("main-got-summary")
        }
    });

    let env = TestEnv::new("explore-subagent", &server);
    let project = env.project("Explore");
    let mut session = env.session("smart", "medium", Some(&project.id));
    let workspace = env
        .runtime_dir
        .join("chats")
        .join(&session.id)
        .join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    std::fs::write(workspace.join("note.txt"), "secret-note: marker-42").unwrap();
    env.db
        .add_project_folder(&project.id, &workspace.display().to_string())
        .unwrap();
    session = env.db.get_session(&session.id).unwrap();

    let content = {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(env.send(&session.id, "locate marker", Vec::new()))
    };
    assert_eq!(content.trim(), "main-got-summary");

    let results = tool_results(&env.session_jsonl(&session.id));
    assert_eq!(
        results.len(),
        1,
        "expected 1 explore tool call: {results:#?}"
    );
    assert_eq!(
        results[0].get("isError").and_then(Value::as_bool),
        Some(false),
        "explore failed: {:#?}",
        results[0]
    );
    let explore_text = serde_json::to_string(&results[0]).unwrap();
    assert!(
        explore_text.contains("found-marker-42"),
        "main agent must receive subagent summary: {explore_text}"
    );

    let seen = subagent_tools_seen.lock().unwrap();
    assert!(!seen.is_empty(), "subagent must have reached loopback mock");
    for tool_list in seen.iter() {
        for forbidden in ["edit", "write", "bash", "explore", "ask_oracle"] {
            assert!(
                !tool_list.iter().any(|t| t == forbidden),
                "readonly subagent must never expose {forbidden}: {tool_list:?}"
            );
        }
    }
}

#[test]
fn repo_map_and_post_edit_json_diagnostics_e2e() {
    let _guard = e2e_lock();
    let extract_hash = |req: &Value, line_num: usize, line_text: &str| -> String {
        let raw = serde_json::to_string(req).expect("request json");
        let needle = format!("{line_num}:");
        let suffix = format!("|{line_text}");
        let mut offset = 0usize;
        while let Some(pos) = raw[offset..].find(&needle) {
            let start = offset + pos + needle.len();
            if raw.len() >= start + 2 + suffix.len()
                && raw[start + 2..start + 2 + suffix.len()] == suffix
            {
                let hh = &raw[start..start + 2];
                if hh.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return hh.to_string();
                }
            }
            offset = start;
        }
        panic!("missing hashline anchor for line {line_num} in {raw}");
    };

    let server = MockServer::start(move |index, request| match index {
        0 => MockReply::tool("read", json!({ "path": "config.json" })),
        1 => {
            let h1 = extract_hash(request, 1, "{");
            MockReply::tool(
                "edit",
                json!({
                    "path": "config.json",
                    "edits": [{ "op": "replace", "start": format!("1:{h1}"), "content": "{broken" }]
                }),
            )
        }
        _ => MockReply::text("diag-checked"),
    });

    let env = TestEnv::new("repomap-diag", &server);
    let project = env.project("RepoMapDiag");
    let mut session = env.session("auto", "medium", Some(&project.id));
    let workspace = env
        .runtime_dir
        .join("chats")
        .join(&session.id)
        .join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    std::fs::write(
        workspace.join("sample.rs"),
        "pub fn important_symbol() {}\n",
    )
    .unwrap();
    let pii_dir = workspace.join("alice@example.com");
    std::fs::create_dir_all(&pii_dir).unwrap();
    std::fs::write(pii_dir.join("billing.rs"), "pub fn billing_report() {}\n").unwrap();
    std::fs::write(workspace.join("config.json"), "{\n  \"ok\": true\n}\n").unwrap();
    env.db
        .add_project_folder(&project.id, &workspace.display().to_string())
        .unwrap();
    session = env.db.get_session(&session.id).unwrap();

    let content = {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(env.send(&session.id, "edit config", Vec::new()))
    };
    assert_eq!(content.trim(), "diag-checked");

    let requests = server.requests();
    let sys = system_message(&requests[0]);
    assert!(
        sys.contains("## Repository symbol map")
            && sys.contains("important_symbol")
            && sys.contains("billing_report"),
        "system prompt must contain repo map symbols: {sys}"
    );
    assert!(
        !sys.contains("alice@example.com"),
        "repo map must pass through DLP masking before reaching the model: {sys}"
    );

    let results = tool_results(&env.session_jsonl(&session.id));
    assert_eq!(
        results.len(),
        2,
        "expected read + edit results: {results:#?}"
    );
    let edit_json = serde_json::to_string(&results[1]).unwrap();
    assert!(
        edit_json.contains("[Diagnostics for config.json:")
            && edit_json.contains("JSON syntax error"),
        "edit tool result must include inline JSON diagnostics: {edit_json}"
    );
    assert_eq!(
        std::fs::read_to_string(workspace.join("config.json")).unwrap(),
        "{broken\n  \"ok\": true\n}\n"
    );
}

#[test]
fn smart_mode_readonly_bash_session_scope_and_show_preview_e2e() {
    let server = MockServer::start(|index, _| match index {
        0 => MockReply::tool("bash", json!({ "command": "pwd" })),
        1 => MockReply::tool(
            "write",
            json!({ "path": "demo.html", "content": "<!doctype html><h1>Hello Preview</h1>" }),
        ),
        2 => MockReply::tool(
            "write",
            json!({ "path": "second.html", "content": "<p>Second</p>" }),
        ),
        3 => MockReply::tool(
            "show_preview",
            json!({ "target": "demo.html", "title": "Demo Page" }),
        ),
        _ => MockReply::text("preview-and-smart-ok"),
    });
    let env = TestEnv::new("smart-preview", &server);
    let session = env.session("smart", "medium", None);
    let workspace = env
        .runtime_dir
        .join("chats")
        .join(&session.id)
        .join("workspace");

    let preview_events = Arc::new(Mutex::new(
        Vec::<g_harness_lib::test_support::PreviewPayload>::new(),
    ));
    let preview_events_for_listener = preview_events.clone();
    env.app.listen(
        g_harness_lib::test_support::PREVIEW_OPEN_EVENT,
        move |event| {
            if let Ok(payload) =
                serde_json::from_str::<g_harness_lib::test_support::PreviewPayload>(event.payload())
            {
                preview_events_for_listener.lock().unwrap().push(payload);
            }
        },
    );

    let approvals = Arc::new(AtomicUsize::new(0));
    let approvals_for_listener = approvals.clone();
    let pool_for_listener = env.app.state::<AppState>().pool.clone();
    let bridge_for_listener = env.app.state::<AppState>().bridge.clone();
    let sid = session.id.clone();
    env.install_approval_listener(
        &session.id,
        Arc::new(move |title, _message| {
            approvals_for_listener.fetch_add(1, Ordering::SeqCst);
            assert!(
                title.to_lowercase().contains("write"),
                "only the first write should prompt (not read-only pwd or show_preview): {title}"
            );
            bridge_for_listener.add_approved_scope(&sid, "writes");
            let runtime = pool_for_listener.get(&sid).expect("live runtime");
            g_harness_lib::test_support::add_approved_scope(&runtime.sandbox_file(), "writes")
                .expect("persist writes scope");
            true
        }),
    );

    let content = {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(env.send(&session.id, "inspect, write html, preview", Vec::new()))
    };
    assert_eq!(content.trim(), "preview-and-smart-ok");
    assert_eq!(
        approvals.load(Ordering::SeqCst),
        1,
        "read-only pwd, second write (session-approved), and show_preview must not prompt"
    );
    assert_eq!(
        std::fs::read_to_string(workspace.join("second.html")).unwrap(),
        "<p>Second</p>"
    );

    let events = preview_events.lock().unwrap().clone();
    assert_eq!(
        events.len(),
        1,
        "expected 1 preview-open event: {events:#?}"
    );
    assert_eq!(events[0].kind, "file");
    assert_eq!(events[0].title, "Demo Page");
    let url = events[0].url.as_str();
    assert!(url.starts_with("http://127.0.0.1:"), "{url}");

    // Verify the live loopback PreviewServer actually serves demo.html over HTTP.
    let without_scheme = url.strip_prefix("http://").unwrap();
    let (host_port, path) = without_scheme.split_once('/').unwrap();
    let mut stream = TcpStream::connect(host_port).expect("connect preview server");
    stream
        .write_all(
            format!("GET /{path} HTTP/1.1\r\nHost: {host_port}\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
    assert!(response.contains("<h1>Hello Preview</h1>"), "{response}");
}

#[test]
fn fork_and_truncate_preserve_pi_session_continuity_e2e() {
    let server = MockServer::start(|index, _| match index {
        0 => MockReply::text("Got alpha=42"),
        1 => MockReply::text("Got beta=99"),
        2 => MockReply::text("Fork sees alpha=42"),
        _ => MockReply::text("Truncated sees alpha=42 and gamma=7"),
    });
    let env = TestEnv::new("fork-truncate", &server);
    let session = env.session("smart", "medium", None);

    let rt = tokio::runtime::Runtime::new().unwrap();
    let r1 = rt.block_on(env.send(&session.id, "remember alpha=42", Vec::new()));
    assert_eq!(r1.trim(), "Got alpha=42");
    let r2 = rt.block_on(env.send(&session.id, "now beta=99", Vec::new()));
    assert_eq!(r2.trim(), "Got beta=99");

    let msgs = env.db.messages(&session.id).unwrap();
    assert_eq!(msgs.len(), 4);
    let turn1_assistant_id = msgs[1].id.clone();
    let turn2_user_id = msgs[2].id.clone();

    // 1. Fork after turn 1 and rebuild pi's session file: next prompt must
    // attach cleanly and carry turn 1 (not turn 2) to the model.
    let forked = env
        .db
        .fork_session(&session.id, &turn1_assistant_id)
        .expect("fork session");
    g_harness_lib::test_support::rebuild_pi_session_file(&env.db, &env.runtime_dir, &forked.id)
        .expect("rebuild forked pi session");
    let r_fork = rt.block_on(env.send(&forked.id, "what is alpha?", Vec::new()));
    assert_eq!(r_fork.trim(), "Fork sees alpha=42");

    let reqs = server.requests();
    let fork_req_json = serde_json::to_string(&reqs[2]).unwrap();
    assert!(
        fork_req_json.contains("remember alpha=42") && fork_req_json.contains("Got alpha=42"),
        "forked turn must include turn 1 history: {fork_req_json}"
    );
    assert!(
        !fork_req_json.contains("beta=99"),
        "forked turn must not leak turn 2 after fork point: {fork_req_json}"
    );

    // 2. Truncate turn 2 (Edit & Resend / Regenerate), drop pooled process,
    // rebuild pi's session file, and send replacement turn 2.
    env.app.state::<AppState>().pool.drop_session(&session.id);
    env.db
        .truncate_session_from_message(&session.id, &turn2_user_id)
        .expect("truncate turn 2");
    g_harness_lib::test_support::rebuild_pi_session_file(&env.db, &env.runtime_dir, &session.id)
        .expect("rebuild truncated pi session");
    let r_trunc = rt.block_on(env.send(&session.id, "instead gamma=7", Vec::new()));
    assert_eq!(r_trunc.trim(), "Truncated sees alpha=42 and gamma=7");

    let reqs = server.requests();
    let trunc_req_json = serde_json::to_string(&reqs[3]).unwrap();
    assert!(
        trunc_req_json.contains("remember alpha=42") && trunc_req_json.contains("instead gamma=7"),
        "truncated turn must keep turn 1 and include replacement prompt: {trunc_req_json}"
    );
    assert!(
        !trunc_req_json.contains("beta=99"),
        "truncated turn must not replay deleted turn 2: {trunc_req_json}"
    );
}

#[test]
fn agent_sees_g_harness_identity_and_clean_bash_env_e2e() {
    let server = MockServer::start(|index, _| match index {
        0 => MockReply::tool(
            "bash",
            json!({
                "command": "node -e \"const p=require('path');const entries=(process.env.PATH||'').split(p.delimiter);const pathLeaks=entries.filter(e=>{const segs=e.toLowerCase().split(p.sep);return segs.includes('.pi')||(segs.includes('chats')&&segs.includes('agent'));});console.log(JSON.stringify({leaked:Object.keys(process.env).filter(k=>/^(PI_|G_HARNESS_|OPENAI_API_KEY|ANTHROPIC_API_KEY)/i.test(k)),pathLeaks,cwd:process.cwd()}))\""
            }),
        ),
        _ => MockReply::text("identity-and-env-clean"),
    });
    let env = TestEnv::new("identity-clean", &server);
    let session = env.session("auto", "medium", None);

    let rt = tokio::runtime::Runtime::new().unwrap();
    let reply = rt.block_on(env.send(&session.id, "check identity and env", Vec::new()));
    assert_eq!(reply.trim(), "identity-and-env-clean");

    let reqs = server.requests();
    assert!(
        reqs.len() >= 2,
        "expected initial request + tool-result follow-up, got {}",
        reqs.len()
    );

    // 1. Inspect the exact system message delivered to the LLM (including <cwd>).
    let messages = reqs[0]["messages"]
        .as_array()
        .expect("messages array in first request");
    let system_text: String = messages
        .iter()
        .filter(|m| m["role"].as_str() == Some("system"))
        .map(|m| {
            m["content"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| m["content"].to_string())
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        system_text.contains("G Harness"),
        "system message must identify G Harness: {system_text}"
    );
    assert!(
        !system_text.contains("/runtime/pi/") && !system_text.contains("\\runtime\\pi\\"),
        "system message must not expose runtime/pi path: {system_text}"
    );
    let temp_root = std::env::temp_dir().display().to_string();
    let scrubbed = system_text
        .replace(&temp_root, "<TMP>")
        .replace(&temp_root.replace('\\', "/"), "<TMP>");
    let standalone_pi = regex::Regex::new(r"(?i)\bpi\b").unwrap();
    let leaks: Vec<&str> = standalone_pi
        .find_iter(&scrubbed)
        .map(|m| m.as_str())
        .collect();
    assert!(
        leaks.is_empty(),
        "LLM system prompt leaked standalone pi tokens {leaks:?}:\n{scrubbed}"
    );

    // 2. Inspect the bash tool result returned to the LLM on turn 2.
    let tool_messages = reqs[1]["messages"]
        .as_array()
        .expect("messages array in second request");
    let tool_output = tool_messages
        .iter()
        .find(|m| m["role"].as_str() == Some("tool"))
        .map(|m| {
            m["content"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| m["content"].to_string())
        })
        .expect("tool result message from bash");
    let json_line = tool_output
        .lines()
        .find(|line| line.trim().starts_with('{'))
        .unwrap_or_else(|| panic!("expected JSON output from bash, got: {tool_output}"));
    let parsed: serde_json::Value = serde_json::from_str(json_line)
        .unwrap_or_else(|err| panic!("invalid bash JSON ({err}): {tool_output}"));
    assert_eq!(
        parsed["leaked"].as_array().map(Vec::len),
        Some(0),
        "bash leaked PI/G_HARNESS/API_KEY env vars: {parsed}"
    );
    assert_eq!(
        parsed["pathLeaks"].as_array().map(Vec::len),
        Some(0),
        "bash PATH leaked internal agent or .pi directory: {parsed}"
    );
    let cwd = parsed["cwd"].as_str().unwrap_or("");
    assert!(
        cwd.contains("chats") && !cwd.contains("\\pi\\") && !cwd.contains("/pi/"),
        "bash cwd must live under runtime/chats, got: {cwd}"
    );
}

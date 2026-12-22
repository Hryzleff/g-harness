//! Real background task manager owned by the Rust host.
//!
//! Each background task is an OS child process scoped to one chat session.
//! Processes live in `AppState` (not inside the `pi` Node.js child), so they
//! survive `pi` restarts, stream masked output live to the UI after a turn
//! ends, can be stopped from either the UI or the model, and are terminated
//! cleanly when their session is deleted or the app exits.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::process::Command;
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

use crate::db::Db;
use crate::error::AppError;
use crate::masking::{self, MaskingPolicy, StreamingMasker};
use crate::shell_env;

pub const BG_TASK_EVENT: &str = "bg-task-event";
pub const BG_PORT_ENV: &str = "G_HARNESS_BG_PORT";
pub const BG_TOKEN_ENV: &str = "G_HARNESS_BG_TOKEN";
pub const TASK_OUTPUT_LIMIT: usize = 200_000;
const DEFAULT_TAIL_LINES: usize = 80;
const MAX_TITLE_CHARS: usize = 120;
const MAX_IPC_REQUEST_BYTES: u64 = 256 * 1024;
const IPC_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BgTaskStatus {
    Running,
    Done,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BgTask {
    pub id: String,
    pub session_id: String,
    pub title: String,
    pub command: String,
    pub status: BgTaskStatus,
    pub output: String,
    pub started_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum BgTaskEvent {
    Started {
        session_id: String,
        task: BgTask,
    },
    Output {
        session_id: String,
        task_id: String,
        chunk: String,
    },
    Exited {
        session_id: String,
        task_id: String,
        status: BgTaskStatus,
        duration_ms: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        exit_code: Option<i32>,
    },
}

struct BgTaskRecord {
    task: BgTask,
    order: u64,
    kill_tx: Option<oneshot::Sender<()>>,
    job: Option<Arc<crate::os_sandbox::ProcessJob>>,
}

pub type EventSink = Arc<dyn Fn(BgTaskEvent) + Send + Sync>;
pub type PreviewSink = Arc<dyn Fn(crate::preview_server::PreviewPayload) + Send + Sync>;

pub struct BgTaskManager {
    db: Arc<Db>,
    emit: EventSink,
    token: String,
    ipc_port: u16,
    runtime_dir: OnceLock<PathBuf>,
    preview: OnceLock<(Arc<crate::preview_server::PreviewServer>, PreviewSink)>,
    tasks: Mutex<HashMap<String, BgTaskRecord>>,
    next_order: Mutex<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IpcRequest {
    token: String,
    session_id: String,
    action: String,
    #[serde(default)]
    command: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    task_id: Option<String>,
    #[serde(default)]
    tail_lines: Option<usize>,
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    prompt: Option<String>,
    #[serde(default)]
    context: Option<String>,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    target: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct IpcResponse {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

impl BgTaskManager {
    /// Binds a loopback IPC listener synchronously (suitable for Tauri `setup`)
    /// and returns `(manager, std_listener)`. Call [`Self::spawn_ipc_loop`] once
    /// a Tokio runtime is available.
    pub fn bind(
        db: Arc<Db>,
        emit: EventSink,
    ) -> Result<(Arc<Self>, std::net::TcpListener), AppError> {
        let std_listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        std_listener.set_nonblocking(true)?;
        let ipc_port = std_listener.local_addr()?.port();
        let manager = Arc::new(Self {
            db,
            emit,
            token: Uuid::new_v4().to_string(),
            ipc_port,
            runtime_dir: OnceLock::new(),
            preview: OnceLock::new(),
            tasks: Mutex::new(HashMap::new()),
            next_order: Mutex::new(0),
        });
        Ok((manager, std_listener))
    }

    pub fn set_runtime_dir(&self, dir: PathBuf) {
        let _ = self.runtime_dir.set(dir);
    }

    pub fn set_preview(
        &self,
        server: Arc<crate::preview_server::PreviewServer>,
        emit: PreviewSink,
    ) {
        let _ = self.preview.set((server, emit));
    }

    /// Returns true if a running background task with the given `title` and
    /// `command` is already active for `session_id` (used to avoid overlapping
    /// scheduled job runs).
    pub fn has_running_task(&self, session_id: &str, title: &str, command: &str) -> bool {
        let policy = self.session_masking_policy(session_id);
        let expected_title =
            masking::mask_with(&first_line(title.trim(), MAX_TITLE_CHARS), &policy).text;
        let expected_cmd = masking::mask_with(command.trim(), &policy).text;
        let tasks = self
            .tasks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        tasks.values().any(|record| {
            record.task.session_id == session_id
                && record.task.status == BgTaskStatus::Running
                && record.task.title == expected_title
                && record.task.command == expected_cmd
        })
    }

    pub fn ipc_port(&self) -> u16 {
        self.ipc_port
    }

    pub fn ipc_token(&self) -> &str {
        &self.token
    }

    pub fn env_pairs(&self) -> Vec<(String, String)> {
        vec![
            (BG_PORT_ENV.to_string(), self.ipc_port.to_string()),
            (BG_TOKEN_ENV.to_string(), self.token.clone()),
        ]
    }

    /// Runs the loopback JSON-line IPC accept loop until the runtime stops.
    pub async fn run_ipc_loop(self: Arc<Self>, std_listener: std::net::TcpListener) {
        let listener = match TcpListener::from_std(std_listener) {
            Ok(listener) => listener,
            Err(err) => {
                eprintln!("[g-harness] bg-task IPC failed to enter tokio runtime: {err}");
                return;
            }
        };
        loop {
            let Ok((stream, _addr)) = listener.accept().await else {
                continue;
            };
            let manager = self.clone();
            tokio::spawn(async move {
                manager.handle_ipc_connection(stream).await;
            });
        }
    }

    async fn handle_ipc_connection(self: Arc<Self>, stream: tokio::net::TcpStream) {
        let (reader, mut writer) = stream.into_split();
        let mut line = String::new();
        let mut buf_reader = BufReader::new(reader.take(MAX_IPC_REQUEST_BYTES));
        let read_ok = matches!(
            tokio::time::timeout(IPC_READ_TIMEOUT, buf_reader.read_line(&mut line)).await,
            Ok(Ok(n)) if n > 0
        );
        if !read_ok || line.trim().is_empty() {
            return;
        }
        let response = match serde_json::from_str::<IpcRequest>(line.trim()) {
            Ok(req) => self.handle_ipc_request(req).await,
            Err(err) => IpcResponse {
                ok: false,
                data: None,
                error: Some(format!("Invalid IPC request: {err}")),
            },
        };
        if let Ok(mut encoded) = serde_json::to_string(&response) {
            encoded.push('\n');
            let _ = writer.write_all(encoded.as_bytes()).await;
            let _ = writer.shutdown().await;
        }
    }

    async fn handle_ipc_request(self: &Arc<Self>, req: IpcRequest) -> IpcResponse {
        if req.token != self.token {
            return IpcResponse {
                ok: false,
                data: None,
                error: Some("Unauthorized background task IPC token".into()),
            };
        }
        let session_id = req.session_id.trim();
        if session_id.is_empty() {
            return IpcResponse {
                ok: false,
                data: None,
                error: Some("Missing sessionId in background task request".into()),
            };
        }

        match req.action.as_str() {
            "start" => {
                let command = req.command.unwrap_or_default();
                match self.start_task(
                    session_id,
                    &command,
                    req.title.as_deref(),
                    req.cwd.as_deref(),
                ) {
                    Ok(task) => IpcResponse {
                        ok: true,
                        data: serde_json::to_value(task).ok(),
                        error: None,
                    },
                    Err(err) => IpcResponse {
                        ok: false,
                        data: None,
                        error: Some(err.to_string()),
                    },
                }
            }
            "list" => {
                let tasks = self.list_for_session(session_id);
                let summaries: Vec<serde_json::Value> = tasks
                    .into_iter()
                    .map(|t| {
                        serde_json::json!({
                            "id": t.id,
                            "title": t.title,
                            "command": t.command,
                            "status": t.status,
                            "startedAt": t.started_at,
                            "durationMs": t.duration_ms,
                            "exitCode": t.exit_code,
                            "pid": t.pid,
                        })
                    })
                    .collect();
                IpcResponse {
                    ok: true,
                    data: Some(serde_json::Value::Array(summaries)),
                    error: None,
                }
            }
            "status" => {
                let task_id = req.task_id.unwrap_or_default();
                let tail = req.tail_lines.unwrap_or(DEFAULT_TAIL_LINES).clamp(1, 500);
                match self.task_status(session_id, task_id.trim(), tail) {
                    Ok(payload) => IpcResponse {
                        ok: true,
                        data: Some(payload),
                        error: None,
                    },
                    Err(err) => IpcResponse {
                        ok: false,
                        data: None,
                        error: Some(err.to_string()),
                    },
                }
            }
            "kill" => {
                let task_id = req.task_id.unwrap_or_default();
                match self.kill_task(session_id, task_id.trim()) {
                    Ok(task) => IpcResponse {
                        ok: true,
                        data: serde_json::to_value(task).ok(),
                        error: None,
                    },
                    Err(err) => IpcResponse {
                        ok: false,
                        data: None,
                        error: Some(err.to_string()),
                    },
                }
            }
            "subagent" => {
                match self
                    .run_subagent_ipc(
                        session_id,
                        req.role.as_deref().unwrap_or(""),
                        req.prompt.as_deref().unwrap_or(""),
                        req.context.as_deref(),
                    )
                    .await
                {
                    Ok(payload) => IpcResponse {
                        ok: true,
                        data: Some(payload),
                        error: None,
                    },
                    Err(err) => IpcResponse {
                        ok: false,
                        data: None,
                        error: Some(err.to_string()),
                    },
                }
            }
            "diagnostics" => {
                match self
                    .run_diagnostics_ipc(session_id, req.path.as_deref().unwrap_or(""))
                    .await
                {
                    Ok(diagnostics) => IpcResponse {
                        ok: true,
                        data: Some(serde_json::json!({ "diagnostics": diagnostics })),
                        error: None,
                    },
                    Err(err) => IpcResponse {
                        ok: false,
                        data: None,
                        error: Some(err.to_string()),
                    },
                }
            }
            "preview" => {
                match self.run_preview_ipc(
                    session_id,
                    req.target.as_deref().unwrap_or(""),
                    req.title.as_deref(),
                    req.cwd.as_deref(),
                ) {
                    Ok(payload) => IpcResponse {
                        ok: true,
                        data: serde_json::to_value(payload).ok(),
                        error: None,
                    },
                    Err(err) => IpcResponse {
                        ok: false,
                        data: None,
                        error: Some(err.to_string()),
                    },
                }
            }
            other => IpcResponse {
                ok: false,
                data: None,
                error: Some(format!("Unknown background task action: {other}")),
            },
        }
    }

    async fn run_subagent_ipc(
        &self,
        session_id: &str,
        role: &str,
        prompt: &str,
        context: Option<&str>,
    ) -> Result<serde_json::Value, AppError> {
        let role = role.trim();
        if role != "explore" && role != "oracle" {
            return Err(AppError::Other(format!("Unknown subagent role: {role}")));
        }
        let prompt = prompt.trim();
        if prompt.is_empty() {
            return Err(AppError::Other("Subagent prompt must not be empty".into()));
        }
        let runtime_dir = self
            .runtime_dir
            .get()
            .cloned()
            .ok_or_else(|| AppError::Other("Subagent runtime_dir is not initialized".into()))?;

        let session = self.db.get_session(session_id)?;
        let project = match session.project_id.as_deref() {
            Some(project_id) => Some(self.db.project(project_id)?),
            None => None,
        };
        let masking_policy = self.db.project_masking(session.project_id.as_deref())?;
        let empty_overrides = std::collections::BTreeMap::new();
        let builtin_policy = crate::builtin::policy_for(
            &self.db,
            project
                .as_ref()
                .map(|project| &project.builtin_overrides)
                .unwrap_or(&empty_overrides),
        )?;
        let snapshot = crate::customizations::build_session(&self.db, project.as_ref(), &[])?;
        let project_folders =
            crate::commands::effective_project_folders(&session, project.as_ref());

        let setting_key = if role == "oracle" {
            "oracle_model"
        } else {
            "fast_model"
        };
        let (connection_id, model_id) = crate::commands::resolve_role_model(
            &self.db,
            setting_key,
            &session.connection_id,
            &session.model_id,
        )?;

        let combined_raw = match context.map(str::trim).filter(|c| !c.is_empty()) {
            Some(ctx_text) => format!("{prompt}\n\n{ctx_text}"),
            None => prompt.to_string(),
        };
        let masked_prompt = masking::mask_with(&combined_raw, &masking_policy).text;
        let thinking_level = if role == "oracle" { "high" } else { "low" }.to_string();

        let answer = crate::pi_bridge::run_readonly_subagent(
            self.db.clone(),
            runtime_dir,
            crate::pi_bridge::SubagentContext {
                session_id: session_id.to_string(),
                role: role.to_string(),
                connection_id,
                model_id: model_id.clone(),
                thinking_level,
                prompt: masked_prompt,
                history: String::new(),
                system_addendum: snapshot.system_prompt,
                project_folders,
                project_id: session.project_id.clone(),
                goal: session.goal.clone(),
                builtin: builtin_policy,
                masking: masking_policy,
            },
        )
        .await?;

        let _ = self.db.log_audit(
            Some(session_id),
            session.project_id.as_deref(),
            "subagent_run",
            &serde_json::json!({
                "role": role,
                "modelId": model_id,
            })
            .to_string(),
        );

        Ok(serde_json::json!({
            "role": role,
            "modelId": model_id,
            "answer": answer,
        }))
    }

    async fn run_diagnostics_ipc(
        &self,
        session_id: &str,
        raw_path: &str,
    ) -> Result<Option<String>, AppError> {
        let trimmed = raw_path.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        let runtime_dir =
            self.runtime_dir.get().cloned().ok_or_else(|| {
                AppError::Other("Diagnostics runtime_dir is not initialized".into())
            })?;
        let session = self.db.get_session(session_id)?;
        let project = match session.project_id.as_deref() {
            Some(project_id) => Some(self.db.project(project_id)?),
            None => None,
        };
        let masking_policy = self.db.project_masking(session.project_id.as_deref())?;
        let folders = crate::commands::effective_project_folders(&session, project.as_ref());
        let sandbox = crate::sandbox::build(
            self.db.config_dir(),
            &runtime_dir,
            session_id,
            &session.execution_mode,
            &folders,
            &[],
            &[],
        )?;
        let target = PathBuf::from(trimmed);
        let write_roots = sandbox.write_roots;
        let deny_roots = sandbox.deny_roots;
        let raw_diag = tokio::task::spawn_blocking(move || {
            crate::diagnostics::check_file(&target, &write_roots, &deny_roots)
        })
        .await
        .map_err(|err| AppError::Other(format!("Diagnostics worker failed: {err}")))?;
        Ok(raw_diag.map(|text| masking::mask_with(&text, &masking_policy).text))
    }

    fn run_preview_ipc(
        &self,
        session_id: &str,
        raw_target: &str,
        title: Option<&str>,
        cwd: Option<&str>,
    ) -> Result<crate::preview_server::PreviewPayload, AppError> {
        let runtime_dir = self
            .runtime_dir
            .get()
            .cloned()
            .ok_or_else(|| AppError::Other("Preview runtime_dir is not initialized".into()))?;
        let (server, emit_preview) = self
            .preview
            .get()
            .ok_or_else(|| AppError::Other("Built-in preview server is not running".into()))?;
        let payload =
            server.resolve_target(&self.db, &runtime_dir, session_id, raw_target, title, cwd)?;
        (emit_preview)(payload.clone());
        Ok(payload)
    }

    /// Starts a new background task owned by `session_id` and streams its
    /// masked stdout/stderr into memory and to the UI.
    pub fn start_task(
        self: &Arc<Self>,
        session_id: &str,
        command_str: &str,
        title: Option<&str>,
        cwd: Option<&str>,
    ) -> Result<BgTask, AppError> {
        let trimmed_cmd = command_str.trim();
        if trimmed_cmd.is_empty() {
            return Err(AppError::Other(
                "Background task command must not be empty".into(),
            ));
        }

        let policy = self.session_masking_policy(session_id);
        let masked_cmd = masking::mask_with(trimmed_cmd, &policy).text;
        let raw_title = title
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| first_line(s, MAX_TITLE_CHARS))
            .unwrap_or_else(|| first_line(trimmed_cmd, MAX_TITLE_CHARS));
        let masked_title = masking::mask_with(&raw_title, &policy).text;

        let mut cmd = build_shell_command(trimmed_cmd);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        for key in crate::os_sandbox::STRIPPED_TASK_ENV_VARS {
            cmd.env_remove(key);
        }
        let clean_env =
            crate::os_sandbox::sanitize_task_env(shell_env::spawn_env().into_iter().collect());
        for (key, value) in clean_env {
            cmd.env(key, value);
        }
        let runtime_dir = self
            .runtime_dir
            .get()
            .cloned()
            .unwrap_or_else(|| self.db.config_dir().join("runtime"));
        let session_context = match self.db.get_session(session_id) {
            Ok(session) => {
                let project = match session.project_id.as_deref() {
                    Some(project_id) => Some(self.db.project(project_id)?),
                    None => None,
                };
                let folders =
                    crate::commands::effective_project_folders(&session, project.as_ref());
                let sandbox = crate::sandbox::build(
                    self.db.config_dir(),
                    &runtime_dir,
                    session_id,
                    &session.execution_mode,
                    &folders,
                    &[],
                    &[],
                )?;
                let default_dir = folders
                    .iter()
                    .map(PathBuf::from)
                    .find(|p| p.is_dir())
                    .unwrap_or_else(|| {
                        runtime_dir
                            .join("pi")
                            .join(crate::pi_pool::safe_session_key(session_id))
                            .join("workspace")
                    });
                Some((sandbox, default_dir))
            }
            Err(AppError::Other(msg)) if msg == "Session not found" => None,
            Err(err) => return Err(err),
        };
        let requested_cwd = cwd.map(str::trim).filter(|d| !d.is_empty());
        if let Some((sandbox, default_dir)) = session_context {
            let target_dir = requested_cwd
                .map(Path::new)
                .unwrap_or(default_dir.as_path());
            let safe_dir = crate::os_sandbox::validate_task_cwd(
                target_dir,
                &sandbox.write_roots,
                &sandbox.deny_roots,
            )?;
            cmd.current_dir(safe_dir);
        } else if let Some(dir) = requested_cwd {
            let deny_roots =
                crate::sandbox::forbidden_roots(self.db.config_dir(), &runtime_dir, session_id);
            let safe_dir = crate::os_sandbox::validate_task_cwd(Path::new(dir), &[], &deny_roots)?;
            cmd.current_dir(safe_dir);
        }

        let mut child = cmd
            .spawn()
            .map_err(|err| AppError::Other(format!("Failed to start background task: {err}")))?;
        let pid = child.id();
        let job = crate::os_sandbox::ProcessJob::new().ok().map(|j| {
            if let Some(p) = pid {
                if let Err(err) = j.assign_pid(p) {
                    eprintln!("[bg_tasks] assign_pid({p}) failed: {err}");
                }
            }
            Arc::new(j)
        });
        let monitor_job = job.clone();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        let task_id = format!("bg-{}", &Uuid::new_v4().simple().to_string()[..8]);
        let started_at = now_epoch_ms();
        let task = BgTask {
            id: task_id.clone(),
            session_id: session_id.to_string(),
            title: masked_title,
            command: masked_cmd,
            status: BgTaskStatus::Running,
            output: String::new(),
            started_at,
            duration_ms: None,
            exit_code: None,
            pid,
        };

        let (kill_tx, kill_rx) = oneshot::channel();
        let order = {
            let mut next = self.next_order.lock().unwrap();
            *next += 1;
            *next
        };
        {
            let mut map = self.tasks.lock().unwrap();
            map.insert(
                task_id.clone(),
                BgTaskRecord {
                    task: task.clone(),
                    order,
                    kill_tx: Some(kill_tx),
                    job,
                },
            );
        }

        (self.emit)(BgTaskEvent::Started {
            session_id: session_id.to_string(),
            task: task.clone(),
        });

        let manager = self.clone();
        let owned_session = session_id.to_string();
        let owned_task_id = task_id.clone();
        tokio::spawn(async move {
            manager
                .monitor_child(
                    owned_session,
                    owned_task_id,
                    child,
                    pid,
                    monitor_job,
                    stdout,
                    stderr,
                    policy,
                    kill_rx,
                )
                .await;
        });

        Ok(task)
    }

    #[allow(clippy::too_many_arguments)]
    async fn monitor_child(
        self: Arc<Self>,
        session_id: String,
        task_id: String,
        mut child: tokio::process::Child,
        pid: Option<u32>,
        job: Option<Arc<crate::os_sandbox::ProcessJob>>,
        stdout: Option<tokio::process::ChildStdout>,
        stderr: Option<tokio::process::ChildStderr>,
        policy: MaskingPolicy,
        mut kill_rx: oneshot::Receiver<()>,
    ) {
        let started = Instant::now();
        let (chunk_tx, mut chunk_rx) = mpsc::channel::<String>(64);

        if let Some(out) = stdout {
            let tx = chunk_tx.clone();
            tokio::spawn(async move {
                pipe_reader(out, tx).await;
            });
        }
        if let Some(err) = stderr {
            let tx = chunk_tx.clone();
            tokio::spawn(async move {
                pipe_reader(err, tx).await;
            });
        }
        drop(chunk_tx);

        let mut masker = StreamingMasker::new(policy);
        let mut killed = false;
        let mut exit_status: Option<std::process::ExitStatus> = None;
        let mut streams_closed = false;

        loop {
            tokio::select! {
                biased;
                _ = &mut kill_rx, if !killed => {
                    killed = true;
                    if let Some(job) = job.as_ref() {
                        job.terminate();
                    }
                    terminate_process_tree(pid, &mut child).await;
                }
                maybe_chunk = chunk_rx.recv(), if !streams_closed => {
                    match maybe_chunk {
                        Some(raw) => {
                            let masked = masker.push_delta(&raw);
                            if !masked.is_empty() {
                                self.push_output(&session_id, &task_id, masked);
                            }
                        }
                        None => {
                            streams_closed = true;
                            if exit_status.is_some() {
                                break;
                            }
                        }
                    }
                }
                status_res = child.wait(), if exit_status.is_none() => {
                    exit_status = status_res.ok();
                    if streams_closed {
                        break;
                    }
                }
            }
        }

        let tail = masker.finish();
        if !tail.is_empty() {
            self.push_output(&session_id, &task_id, tail);
        }

        let duration_ms = started.elapsed().as_millis() as i64;
        let exit_code = exit_status.and_then(|s| s.code());
        let final_status = if killed {
            BgTaskStatus::Error
        } else if exit_code == Some(0) {
            BgTaskStatus::Done
        } else {
            BgTaskStatus::Error
        };

        {
            let mut map = self.tasks.lock().unwrap();
            if let Some(record) = map.get_mut(&task_id) {
                record.task.status = final_status;
                record.task.duration_ms = Some(duration_ms);
                record.task.exit_code = exit_code;
                record.kill_tx = None;
                record.job = None;
            }
        }

        (self.emit)(BgTaskEvent::Exited {
            session_id,
            task_id,
            status: final_status,
            duration_ms,
            exit_code,
        });
    }

    fn push_output(&self, session_id: &str, task_id: &str, chunk: String) {
        {
            let mut map = self.tasks.lock().unwrap();
            if let Some(record) = map.get_mut(task_id) {
                append_bounded(&mut record.task.output, &chunk, TASK_OUTPUT_LIMIT);
            }
        }
        (self.emit)(BgTaskEvent::Output {
            session_id: session_id.to_string(),
            task_id: task_id.to_string(),
            chunk,
        });
    }

    pub fn list_for_session(&self, session_id: &str) -> Vec<BgTask> {
        let map = self.tasks.lock().unwrap();
        let mut items: Vec<(u64, BgTask)> = map
            .values()
            .filter(|rec| rec.task.session_id == session_id)
            .map(|rec| (rec.order, rec.task.clone()))
            .collect();
        items.sort_by_key(|(order, _)| *order);
        items.into_iter().map(|(_, task)| task).collect()
    }

    pub fn task_status(
        &self,
        session_id: &str,
        task_id: &str,
        tail_lines: usize,
    ) -> Result<serde_json::Value, AppError> {
        let map = self.tasks.lock().unwrap();
        let record = map
            .get(task_id)
            .filter(|rec| rec.task.session_id == session_id)
            .ok_or_else(|| AppError::Other(format!("Background task not found: {task_id}")))?;
        let task = &record.task;
        let output_tail = tail_of(&task.output, tail_lines);
        Ok(serde_json::json!({
            "id": task.id,
            "title": task.title,
            "command": task.command,
            "status": task.status,
            "startedAt": task.started_at,
            "durationMs": task.duration_ms,
            "exitCode": task.exit_code,
            "pid": task.pid,
            "outputTail": output_tail,
        }))
    }

    /// Requests termination of a running background task belonging to `session_id`.
    pub fn kill_task(&self, session_id: &str, task_id: &str) -> Result<BgTask, AppError> {
        let (task, kill_tx, pid, job) = {
            let mut map = self.tasks.lock().unwrap();
            let record = map
                .get_mut(task_id)
                .filter(|rec| rec.task.session_id == session_id)
                .ok_or_else(|| AppError::Other(format!("Background task not found: {task_id}")))?;
            let tx = record.kill_tx.take();
            let job = record.job.take();
            (record.task.clone(), tx, record.task.pid, job)
        };
        if let Some(job) = job.as_ref() {
            job.terminate();
        }
        if let Some(tx) = kill_tx {
            let _ = tx.send(());
        } else if task.status == BgTaskStatus::Running {
            if let Some(pid) = pid {
                kill_process_tree_sync(pid);
            }
        }
        Ok(task)
    }

    /// Stops and removes all background tasks owned by `session_id`.
    pub fn kill_session(&self, session_id: &str) {
        let doomed: Vec<_> = {
            let mut map = self.tasks.lock().unwrap();
            let ids: Vec<String> = map
                .values()
                .filter(|rec| rec.task.session_id == session_id)
                .map(|rec| rec.task.id.clone())
                .collect();
            ids.into_iter()
                .filter_map(|id| map.remove(&id))
                .map(|rec| (rec.kill_tx, rec.task.pid, rec.task.status, rec.job))
                .collect()
        };
        for (tx, pid, status, job) in doomed {
            if let Some(tx) = tx {
                let _ = tx.send(());
            }
            if status == BgTaskStatus::Running {
                if let Some(job) = job.as_ref() {
                    job.terminate();
                }
                if let Some(pid) = pid {
                    kill_process_tree_sync(pid);
                }
            }
        }
    }

    /// Synchronously stops every running background task on app exit.
    pub fn kill_all(&self) {
        let doomed: Vec<_> = {
            let mut map = self.tasks.lock().unwrap();
            map.drain()
                .map(|(_, rec)| (rec.kill_tx, rec.task.pid, rec.task.status, rec.job))
                .collect()
        };
        for (tx, pid, status, job) in doomed {
            if let Some(tx) = tx {
                let _ = tx.send(());
            }
            if status == BgTaskStatus::Running {
                if let Some(job) = job.as_ref() {
                    job.terminate();
                }
                if let Some(pid) = pid {
                    kill_process_tree_sync(pid);
                }
            }
        }
    }

    fn session_masking_policy(&self, session_id: &str) -> MaskingPolicy {
        let project_id = self
            .db
            .get_session(session_id)
            .ok()
            .and_then(|s| s.project_id);
        self.db
            .project_masking(project_id.as_deref())
            .unwrap_or_default()
    }
}

#[cfg(windows)]
fn resolve_windows_bash() -> Option<std::path::PathBuf> {
    if let Some(explicit) = std::env::var_os("PI_BASH").filter(|s| !s.is_empty()) {
        let candidate = std::path::PathBuf::from(explicit);
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    for fixed in [
        r"C:\Program Files\Git\bin\bash.exe",
        r"C:\Program Files\Git\usr\bin\bash.exe",
        r"C:\Program Files (x86)\Git\bin\bash.exe",
    ] {
        let candidate = std::path::PathBuf::from(fixed);
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let candidate = std::path::PathBuf::from(local).join(r"Programs\Git\bin\bash.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    if let Some(path_env) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_env) {
            let lower = dir.to_string_lossy().to_ascii_lowercase();
            if lower.contains(r"\system32") || lower.contains(r"\windowsapps") {
                continue;
            }
            let candidate = dir.join("bash.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}

fn build_shell_command(command: &str) -> Command {
    #[cfg(windows)]
    {
        if let Some(bash) = resolve_windows_bash() {
            let mut cmd = Command::new(bash);
            cmd.arg("-c").arg(command);
            cmd.creation_flags(crate::pi_pool::CREATE_NO_WINDOW);
            return cmd;
        }
        let mut cmd = Command::new("cmd");
        cmd.arg("/C").arg(command);
        cmd.creation_flags(crate::pi_pool::CREATE_NO_WINDOW);
        cmd
    }
    #[cfg(not(windows))]
    {
        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg(command);
        #[cfg(unix)]
        cmd.process_group(0);
        cmd
    }
}

#[cfg(test)]
fn uses_posix_shell() -> bool {
    #[cfg(windows)]
    {
        resolve_windows_bash().is_some()
    }
    #[cfg(not(windows))]
    {
        true
    }
}

async fn pipe_reader<R: AsyncRead + Unpin>(mut reader: R, tx: mpsc::Sender<String>) {
    let mut buf = [0u8; 4096];
    loop {
        match reader.read(&mut buf).await {
            Ok(0) => break,
            Ok(n) => {
                let text = String::from_utf8_lossy(&buf[..n]).into_owned();
                if tx.send(text).await.is_err() {
                    break;
                }
            }
            Err(_) => break,
        }
    }
}

async fn terminate_process_tree(pid: Option<u32>, child: &mut tokio::process::Child) {
    if let Some(pid) = pid {
        let _ = tokio::task::spawn_blocking(move || kill_process_tree_sync(pid)).await;
    }
    let _ = child.start_kill();
}

/// Kills a specific child PID and its descendants. Never uses `/IM` on Windows.
fn kill_process_tree_sync(pid: u32) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(crate::pi_pool::CREATE_NO_WINDOW)
            .status();
    }
    #[cfg(unix)]
    {
        extern "C" {
            fn kill(pid: i32, sig: i32) -> i32;
        }
        if let Ok(pgid) = i32::try_from(pid) {
            if pgid > 0 {
                // Negative PID signals the entire process group created via `process_group(0)`.
                // SIGTERM (15) then SIGKILL (9) guarantees grandchildren release stdout/stderr pipes.
                unsafe {
                    kill(-pgid, 15);
                    kill(-pgid, 9);
                }
            }
        }
    }
}

fn append_bounded(buf: &mut String, chunk: &str, limit: usize) {
    buf.push_str(chunk);
    if buf.len() > limit {
        let mut cut = buf.len() - limit;
        while cut < buf.len() && !buf.is_char_boundary(cut) {
            cut += 1;
        }
        buf.drain(..cut);
    }
}

fn tail_of(output: &str, lines: usize) -> String {
    let collected: Vec<&str> = output.lines().rev().take(lines).collect();
    collected.into_iter().rev().collect::<Vec<_>>().join("\n")
}

fn first_line(text: &str, max_chars: usize) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    let chars: Vec<char> = line.chars().collect();
    if chars.len() <= max_chars {
        line.to_string()
    } else {
        let truncated: String = chars[..max_chars.saturating_sub(1)].iter().collect();
        format!("{truncated}…")
    }
}

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpStream;

    fn test_db() -> Arc<Db> {
        let dir = std::env::temp_dir().join(format!("gh-bg-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Arc::new(Db::open(&dir.join("test.db")).unwrap())
    }

    async fn send_ipc(port: u16, payload: serde_json::Value) -> serde_json::Value {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let mut line = serde_json::to_string(&payload).unwrap();
        line.push('\n');
        stream.write_all(line.as_bytes()).await.unwrap();
        stream.shutdown().await.unwrap();
        let mut reader = BufReader::new(stream);
        let mut resp = String::new();
        reader.read_line(&mut resp).await.unwrap();
        serde_json::from_str(resp.trim()).unwrap()
    }

    #[tokio::test]
    async fn start_streams_masked_output_and_completes() {
        let events = Arc::new(Mutex::new(Vec::<BgTaskEvent>::new()));
        let sink_events = events.clone();
        let (manager, listener) = BgTaskManager::bind(
            test_db(),
            Arc::new(move |ev| sink_events.lock().unwrap().push(ev)),
        )
        .unwrap();
        tokio::spawn(manager.clone().run_ipc_loop(listener));

        let cmd = "echo hello-bg alice@example.com";
        let task = manager
            .start_task("sess-1", cmd, Some("Echo test"), None)
            .unwrap();
        assert_eq!(task.status, BgTaskStatus::Running);
        assert_eq!(task.title, "Echo test");

        // Wait up to 5s for exit.
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let list = manager.list_for_session("sess-1");
            if list
                .first()
                .is_some_and(|t| t.status != BgTaskStatus::Running)
            {
                let done = &list[0];
                assert_eq!(done.status, BgTaskStatus::Done);
                assert!(done.output.contains("hello-bg"), "output: {}", done.output);
                assert!(
                    !done.output.contains("alice@example.com"),
                    "email must be masked: {}",
                    done.output
                );
                break;
            }
            assert!(Instant::now() < deadline, "task did not finish in time");
            tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        }
    }

    #[tokio::test]
    async fn long_running_task_can_be_killed_and_is_session_isolated() {
        let (manager, listener) = BgTaskManager::bind(test_db(), Arc::new(|_| {})).unwrap();
        let port = manager.ipc_port();
        let token = manager.ipc_token().to_string();
        tokio::spawn(manager.clone().run_ipc_loop(listener));

        // Reject wrong token.
        let bad = send_ipc(
            port,
            serde_json::json!({ "token": "wrong", "sessionId": "s1", "action": "list" }),
        )
        .await;
        assert_eq!(bad["ok"], false);

        let sleep_cmd = if uses_posix_shell() {
            "sleep 30"
        } else {
            "ping -n 30 127.0.0.1 >nul"
        };

        let started = send_ipc(
            port,
            serde_json::json!({
                "token": token,
                "sessionId": "s1",
                "action": "start",
                "command": sleep_cmd,
                "title": "Long sleeper"
            }),
        )
        .await;
        assert_eq!(started["ok"], true, "started: {started}");
        let task_id = started["data"]["id"].as_str().unwrap().to_string();

        // Session s2 cannot see or kill s1's task.
        let s2_list = send_ipc(
            port,
            serde_json::json!({ "token": token, "sessionId": "s2", "action": "list" }),
        )
        .await;
        assert_eq!(s2_list["data"].as_array().unwrap().len(), 0);
        let s2_kill = send_ipc(
            port,
            serde_json::json!({
                "token": token,
                "sessionId": "s2",
                "action": "kill",
                "taskId": task_id
            }),
        )
        .await;
        assert_eq!(s2_kill["ok"], false);

        // Session s1 kills its own task.
        let killed = send_ipc(
            port,
            serde_json::json!({
                "token": token,
                "sessionId": "s1",
                "action": "kill",
                "taskId": task_id
            }),
        )
        .await;
        assert_eq!(killed["ok"], true);

        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let list = manager.list_for_session("s1");
            if list
                .first()
                .is_some_and(|t| t.status != BgTaskStatus::Running)
            {
                assert_eq!(list[0].status, BgTaskStatus::Error);
                break;
            }
            assert!(Instant::now() < deadline, "killed task did not exit");
            tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        }
    }

    #[tokio::test]
    async fn task_strips_secrets_and_rejects_config_dir_cwd() {
        let db = test_db();
        let config_dir = db.config_dir().to_path_buf();
        let (manager, _listener) = BgTaskManager::bind(db, Arc::new(|_| {})).unwrap();

        let err = manager
            .start_task(
                "sess-deny",
                "echo should-fail",
                None,
                Some(&config_dir.display().to_string()),
            )
            .expect_err("cwd containing g-harness.db must be denied");
        assert!(matches!(err, AppError::Denied(_)), "{err}");

        std::env::set_var("OPENAI_API_KEY", "sk-canary-bg-strip");
        std::env::set_var("G_HARNESS_BG_TOKEN", "bg-canary-token");

        let cmd = if uses_posix_shell() {
            "echo KEY=$OPENAI_API_KEY TOK=$G_HARNESS_BG_TOKEN"
        } else {
            "echo KEY=%OPENAI_API_KEY% TOK=%G_HARNESS_BG_TOKEN%"
        };

        let _task = manager
            .start_task("sess-env", cmd, Some("Env check"), None)
            .unwrap();
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let list = manager.list_for_session("sess-env");
            if list
                .first()
                .is_some_and(|t| t.status != BgTaskStatus::Running)
            {
                let out = &list[0].output;
                assert!(!out.contains("sk-canary-bg-strip"), "output: {out}");
                assert!(!out.contains("bg-canary-token"), "output: {out}");
                break;
            }
            assert!(Instant::now() < deadline, "env task did not finish");
            tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        }
        std::env::remove_var("OPENAI_API_KEY");
        std::env::remove_var("G_HARNESS_BG_TOKEN");
    }

    #[tokio::test]
    async fn task_honors_requested_cwd() {
        let db = test_db();
        let workspace = std::env::temp_dir().join(format!("gh-bg-cwd-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&workspace).unwrap();
        std::fs::write(workspace.join("cwd-marker.txt"), "tetris-ready").unwrap();

        let (manager, _listener) = BgTaskManager::bind(db, Arc::new(|_| {})).unwrap();
        let cmd = if uses_posix_shell() {
            "cat cwd-marker.txt"
        } else {
            "type cwd-marker.txt"
        };
        manager
            .start_task(
                "sess-cwd",
                cmd,
                Some("Marker check"),
                Some(&workspace.display().to_string()),
            )
            .unwrap();

        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let list = manager.list_for_session("sess-cwd");
            if list
                .first()
                .is_some_and(|t| t.status != BgTaskStatus::Running)
            {
                assert_eq!(list[0].status, BgTaskStatus::Done, "{}", list[0].output);
                assert!(
                    list[0].output.contains("tetris-ready"),
                    "task did not run inside requested cwd: {}",
                    list[0].output
                );
                break;
            }
            assert!(Instant::now() < deadline, "cwd check task did not finish");
            tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        }

        let _ = std::fs::remove_dir_all(&workspace);
    }

    #[tokio::test]
    async fn session_task_confines_cwd_to_sandbox_write_roots() {
        let db = test_db();
        let runtime_dir = db.config_dir().join("runtime");
        std::fs::create_dir_all(&runtime_dir).unwrap();
        let project_dir = std::env::temp_dir().join(format!("gh-bg-proj-{}", Uuid::new_v4()));
        let outside_dir = std::env::temp_dir().join(format!("gh-bg-outside-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&project_dir).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();
        std::fs::write(project_dir.join("inside.txt"), "project-sandbox-ok").unwrap();

        let project = db
            .insert_project(&crate::models::CreateProjectInput {
                name: "BgSandbox".into(),
                description: String::new(),
                folders: vec![project_dir.display().to_string()],
                mcp_ids: Vec::new(),
            })
            .unwrap();
        let session = db
            .insert_session(&crate::db::NewSession {
                title: "Bg Sandbox Session",
                connection_id: "conn-1",
                model_id: "model-1",
                thinking_level: "medium",
                execution_mode: "smart",
                mcp_ids: &[],
                project_id: Some(&project.id),
            })
            .unwrap();

        let (manager, _listener) = BgTaskManager::bind(db, Arc::new(|_| {})).unwrap();
        manager.set_runtime_dir(runtime_dir);

        // Outside directory must be denied for a real chat session.
        let err = manager
            .start_task(
                &session.id,
                "echo escape",
                None,
                Some(&outside_dir.display().to_string()),
            )
            .expect_err("cwd outside session write_roots must be denied");
        assert!(matches!(err, AppError::Denied(_)), "{err}");

        // Omitted cwd must default to the session's project folder.
        let cmd = if uses_posix_shell() {
            "cat inside.txt"
        } else {
            "type inside.txt"
        };
        manager
            .start_task(&session.id, cmd, Some("Default cwd"), None)
            .unwrap();

        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let list = manager.list_for_session(&session.id);
            if list
                .first()
                .is_some_and(|t| t.status != BgTaskStatus::Running)
            {
                assert_eq!(list[0].status, BgTaskStatus::Done, "{}", list[0].output);
                assert!(
                    list[0].output.contains("project-sandbox-ok"),
                    "default cwd should be project folder: {}",
                    list[0].output
                );
                break;
            }
            assert!(Instant::now() < deadline, "task did not finish");
            tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        }

        let _ = std::fs::remove_dir_all(&project_dir);
        let _ = std::fs::remove_dir_all(&outside_dir);
    }
}

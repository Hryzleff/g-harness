use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Once};
use std::time::{Duration, Instant};

use tokio::io::AsyncWriteExt;
use tokio::process::{Child, ChildStdin};
use tokio::sync::oneshot;

use crate::error::AppError;

/// Separator fed before every value so neighbouring fields cannot bleed into
/// each other (`"ab" + "c"` must not hash like `"a" + "bc"`).
const SEP: char = '\u{1f}';

/// Fingerprint of everything fixed at spawn time. Different spawn-time inputs
/// produce different revisions (barring 64-bit hash collisions).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ConfigRevision(pub u64);

/// The spawn-time inputs that go into a [`ConfigRevision`].
#[derive(Clone, Copy)]
pub struct RevisionInputs<'a> {
    // The connection is part of the spawn: `models.json` and the child env are
    // written from it, and a live process keeps the endpoint and key it was
    // started with. Editing them in place therefore has to invalidate it.
    pub connection_id: &'a str,
    pub provider: &'a str,
    pub base_url: &'a str,
    pub protocol: &'a str,
    pub api_key: &'a str,
    pub model_id: &'a str,
    pub thinking_level: &'a str,
    pub execution_mode: &'a str,
    pub goal: Option<&'a str>,
    pub builtin_ids: &'a [String],
    pub project_folders: &'a [String],
    pub mcp_json: &'a str,
    pub rules_text: &'a str,
    pub skills_fingerprint: &'a str,
    pub prompts_fingerprint: &'a str,
}

fn feed(hasher: &mut DefaultHasher, value: &str) {
    SEP.hash(hasher);
    value.len().hash(hasher);
    value.hash(hasher);
}

fn feed_list(hasher: &mut DefaultHasher, values: &[String]) {
    SEP.hash(hasher);
    values.len().hash(hasher);
    for value in values {
        feed(hasher, value);
    }
}

/// A short fingerprint of an API key. The revision only has to notice that the
/// key changed; the secret itself never enters the revision value.
fn key_fingerprint(key: &str) -> String {
    let mut hasher = DefaultHasher::new();
    feed(&mut hasher, key);
    format!("{:016x}", hasher.finish())
}

pub fn config_revision(inputs: &RevisionInputs<'_>) -> ConfigRevision {
    let mut hasher = DefaultHasher::new();
    feed(&mut hasher, inputs.connection_id);
    feed(&mut hasher, inputs.provider);
    feed(&mut hasher, inputs.base_url);
    feed(&mut hasher, inputs.protocol);
    feed(&mut hasher, &key_fingerprint(inputs.api_key));
    feed(&mut hasher, inputs.model_id);
    feed(&mut hasher, inputs.thinking_level);
    feed(&mut hasher, inputs.execution_mode);
    match inputs.goal {
        Some(goal) => {
            1u8.hash(&mut hasher);
            feed(&mut hasher, goal);
        }
        None => 0u8.hash(&mut hasher),
    }
    // Order is part of the fingerprint: reordering folders or builtins changes
    // the system prompt, so it must change the revision.
    feed_list(&mut hasher, inputs.builtin_ids);
    feed_list(&mut hasher, inputs.project_folders);
    feed(&mut hasher, inputs.mcp_json);
    feed(&mut hasher, inputs.rules_text);
    feed(&mut hasher, inputs.skills_fingerprint);
    feed(&mut hasher, inputs.prompts_fingerprint);
    ConfigRevision(hasher.finish())
}

/// Reduce a chat id to a single safe path component: ASCII alphanumerics plus
/// `-` and `_`, everything else becomes `-`. Keeps `..` and separators out of
/// per-chat directories.
pub fn safe_session_key(session_id: &str) -> String {
    session_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect()
}

/// Subdirectory inside `runtime_dir` holding per-chat agent, session, and
/// workspace trees (`<runtime>/chats/<id>`).
pub const RUNTIME_SESSIONS_DIR: &str = "chats";

/// Legacy subdirectory used by earlier builds (`<runtime>/pi/<id>`). Retained
/// solely so sandbox deny rules and chat deletion also cover pre-upgrade trees.
pub const LEGACY_RUNTIME_SESSIONS_DIR: &str = "pi";

/// Root directory for all per-chat runtime trees: `<runtime>/chats`.
pub fn runtime_sessions_root(runtime_dir: &Path) -> PathBuf {
    runtime_dir.join(RUNTIME_SESSIONS_DIR)
}

/// Root directory for one chat's runtime files: `<runtime>/chats/<id>`.
pub fn session_root(runtime_dir: &Path, session_id: &str) -> PathBuf {
    runtime_sessions_root(runtime_dir).join(safe_session_key(session_id))
}

/// Legacy root directory for one chat's pre-upgrade runtime files: `<runtime>/pi/<id>`.
pub fn legacy_session_root(runtime_dir: &Path, session_id: &str) -> PathBuf {
    runtime_dir
        .join(LEGACY_RUNTIME_SESSIONS_DIR)
        .join(safe_session_key(session_id))
}

/// Default workspace directory for a chat without attached project folders:
/// `<runtime>/chats/<id>/workspace`.
pub fn session_workspace_dir(runtime_dir: &Path, session_id: &str) -> PathBuf {
    session_root(runtime_dir, session_id).join("workspace")
}

/// Directory holding runtime session files for one chat: `<runtime>/chats/<id>/sessions`.
pub fn session_dir(runtime_dir: &Path, session_id: &str) -> PathBuf {
    session_root(runtime_dir, session_id).join("sessions")
}

/// How the pi process should be started for a chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Bootstrap {
    Create {
        session_id: String,
        session_dir: PathBuf,
    },
    Attach {
        path: PathBuf,
    },
}

const LEGACY_SESSION_MESSAGE: &str = "Session history file is missing — start a new chat; previous messages remain readable and searchable via search_sessions";

/// Decide how to bootstrap pi: create a fresh session, or attach to the stored
/// session file. A chat whose history actually settled in pi but whose session
/// file is unreachable is an error, not an empty context; a chat that never
/// finished a turn may start over with a fresh session (the caller clears the
/// stale path), because `pi` writes the session file lazily and a chat whose
/// first turn died before the first entry reached disk has nothing to attach to.
/// An empty or whitespace-only stored path is treated as absent.
pub fn bootstrap_plan(
    runtime_dir: &Path,
    session_id: &str,
    stored_session_path: Option<&str>,
    has_settled_turn: bool,
) -> Result<Bootstrap, AppError> {
    let stored = stored_session_path.filter(|path| !path.trim().is_empty());
    if let Some(path) = stored {
        if Path::new(path).is_file() {
            return Ok(Bootstrap::Attach {
                path: PathBuf::from(path),
            });
        }
    }
    if has_settled_turn {
        return Err(AppError::Other(LEGACY_SESSION_MESSAGE.to_string()));
    }
    Ok(Bootstrap::Create {
        session_id: session_id.to_string(),
        session_dir: session_dir(runtime_dir, session_id),
    })
}

/// Default idle window after which a pooled pi process is evicted.
pub const DEFAULT_IDLE_SECS: u64 = 900;

/// Idle window for the pool: [`DEFAULT_IDLE_SECS`] unless `PI_POOL_IDLE_SECS`
/// parses as a positive `u64`. An unparsable override is ignored, never fatal.
/// `0` is treated as unset as well: "evict everything on the next sweep" is not
/// a useful idle window, and an operator writing `0` almost certainly meant
/// "use the default".
pub fn idle_timeout() -> Duration {
    let raw = std::env::var("PI_POOL_IDLE_SECS").ok();
    Duration::from_secs(idle_secs(raw.as_deref()))
}

fn idle_secs(raw: Option<&str>) -> u64 {
    raw.and_then(|raw| raw.trim().parse::<u64>().ok())
        .filter(|secs| *secs > 0)
        .unwrap_or(DEFAULT_IDLE_SECS)
}

/// `app_settings` key that opts into a warm spare process. Absent or anything
/// other than `1`/`true` means OFF: the spare is never started by default.
pub const WARM_SPARE_SETTING: &str = "pi_warm_spare";

/// What a spare process was prepared for. A spare is only handed to a chat that
/// asks for the same directory *and* the same spawn-time configuration; there is
/// no "close enough" reuse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpareKey {
    pub working_dir: PathBuf,
    pub revision: ConfigRevision,
}

/// Whether the persisted [`WARM_SPARE_SETTING`] opts in. Only an explicit `1` or
/// `true` (any case) enables the spare; every other value — including an empty
/// string and the unset key — keeps it off.
pub fn warm_spare_enabled(value: Option<&str>) -> bool {
    value.is_some_and(|value| value == "1" || value.eq_ignore_ascii_case("true"))
}

/// Whether a spare prepared for `spare` can serve a chat in `working_dir` with
/// `revision`. Directory comparison follows the platform ([`same_path`]), so a
/// differently-cased Windows path is still the same directory.
pub fn spare_matches(spare: &SpareKey, working_dir: &Path, revision: ConfigRevision) -> bool {
    spare.revision == revision && same_path(&spare.working_dir, working_dir)
}

/// Why a process is started with no previous process to reuse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartReason {
    /// Nothing was tracked for this chat.
    Cold,
    /// A previous process was evicted for idleness.
    Evicted,
}

/// Why a tracked process has to be replaced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestartReason {
    /// Spawn-time configuration differs from the tracked revision.
    RevisionChanged,
    /// The tracked process is no longer running.
    ProcessExited,
}

/// What to do with the process slot of one chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reuse {
    Keep,
    Start(StartReason),
    Restart(RestartReason),
}

#[derive(Debug, Clone, Copy)]
struct PoolEntry {
    revision: ConfigRevision,
    last_used: Instant,
}

/// Which processes the pool believes it owns, and when each was last used.
#[derive(Default)]
pub struct PoolState {
    entries: HashMap<String, PoolEntry>,
}

impl PoolState {
    /// Decide the fate of the process slot for `session_id`. The pool holds no
    /// live handles, so liveness and the current configuration are passed in by
    /// the caller that owns the process table.
    pub fn decide(&self, session_id: &str, revision: ConfigRevision, alive: bool) -> Reuse {
        match self.entries.get(session_id) {
            Some(_) if !alive => Reuse::Restart(RestartReason::ProcessExited),
            Some(entry) if entry.revision != revision => {
                Reuse::Restart(RestartReason::RevisionChanged)
            }
            Some(_) => Reuse::Keep,
            None => Reuse::Start(StartReason::Cold),
        }
    }

    /// Record that a process for `session_id` serves `revision` as of `now`.
    pub fn touch(&mut self, session_id: &str, revision: ConfigRevision, now: Instant) {
        self.entries.insert(
            session_id.to_string(),
            PoolEntry {
                revision,
                last_used: now,
            },
        );
    }

    /// Refresh a *tracked* entry's last use, without creating one. Used by
    /// [`PiPool::write`]: a concurrent `drop_session` may already have removed
    /// the entry, and resurrecting it would leave the pool thinking a process
    /// exists when its runtime is gone.
    pub fn refresh(&mut self, session_id: &str, now: Instant) {
        if let Some(entry) = self.entries.get_mut(session_id) {
            entry.last_used = now;
        }
    }

    /// Drop any bookkeeping for `session_id` (evicted, exited, or closed).
    pub fn forget(&mut self, session_id: &str) {
        self.entries.remove(session_id);
    }

    /// Sessions idle for at least `idle` and not reported busy, sorted so the
    /// caller evicts in a deterministic order.
    pub fn expired(
        &self,
        now: Instant,
        idle: Duration,
        busy: &dyn Fn(&str) -> bool,
    ) -> Vec<String> {
        let mut victims: Vec<String> = self
            .entries
            .iter()
            .filter(|(id, entry)| now.duration_since(entry.last_used) >= idle && !busy(id.as_str()))
            .map(|(id, _)| id.clone())
            .collect();
        victims.sort();
        victims
    }
}

#[cfg(test)]
impl PoolState {
    /// Backdate `session_id`'s last use to `now - by`, for idle tests that must
    /// not build a past `Instant` with the panicking `-` operator themselves.
    /// If the clock cannot represent that instant the entry keeps its current
    /// timestamp, so the test's assertion on the victim list fails loudly
    /// instead of the test panicking.
    pub(crate) fn age(&mut self, session_id: &str, by: Duration, now: Instant) {
        let Some(entry) = self.entries.get_mut(session_id) else {
            return;
        };
        if let Some(aged) = now.checked_sub(by) {
            entry.last_used = aged;
        }
    }
}

/// Whether persisted history still belongs to the session file pi would attach
/// to. Consistency is judged on `sessionFile` + `pi_leaf_id` only — message text
/// comparison is never allowed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriftVerdict {
    Consistent,
    Drifted(String),
}

/// Compare two paths the way the platform would, not byte by byte.
/// `Path::components` already treats `/` and `\` as the same separator on
/// Windows; on top of that, Windows paths are compared case-insensitively,
/// because `pi` may echo a different case than `app_data_dir().join(...)`
/// produced. Any real difference — or a missing actual path — still reports a
/// difference.
fn same_path(expected: &Path, actual: &Path) -> bool {
    let mut left = expected.components();
    let mut right = actual.components();
    loop {
        match (left.next(), right.next()) {
            (None, None) => return true,
            (Some(left), Some(right)) if path_part_eq(left.as_os_str(), right.as_os_str()) => {}
            _ => return false,
        }
    }
}

#[cfg(windows)]
fn path_part_eq(left: &OsStr, right: &OsStr) -> bool {
    left.to_string_lossy().to_lowercase() == right.to_string_lossy().to_lowercase()
}

#[cfg(not(windows))]
fn path_part_eq(left: &OsStr, right: &OsStr) -> bool {
    left == right
}

/// One entry of pi's session tree: enough to walk the branch the stored leaf is
/// expected to live on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryLink {
    pub id: String,
    pub parent_id: Option<String>,
}

/// Whether `leaf` is `current` itself or a real ancestor of it. Walks the
/// `parentId` chain, so a leaf that merely exists elsewhere in the file (a
/// sibling or an abandoned branch) is not accepted.
fn leaf_is_on_branch(leaf: &str, current: &str, entries: &[EntryLink]) -> bool {
    let parents: HashMap<&str, Option<&str>> = entries
        .iter()
        .map(|entry| (entry.id.as_str(), entry.parent_id.as_deref()))
        .collect();
    let mut cursor = Some(current);
    let mut steps = 0usize;
    while let Some(id) = cursor {
        if id == leaf {
            return true;
        }
        steps += 1;
        if steps > parents.len() + 1 {
            // A cyclic or foreign chain says nothing about the stored leaf.
            return false;
        }
        cursor = parents.get(id).copied().flatten();
    }
    false
}

pub fn drift_verdict(
    expected_session_file: &Path,
    actual_session_file: Option<&str>,
    stored_leaf: Option<&str>,
    current_leaf: Option<&str>,
    entries: &[EntryLink],
) -> DriftVerdict {
    let same = match actual_session_file {
        Some(actual) => same_path(expected_session_file, Path::new(actual)),
        None => false,
    };
    if !same {
        return DriftVerdict::Drifted(format!(
            "Session file mismatch: expected {}, got {:?}",
            expected_session_file.display(),
            actual_session_file
        ));
    }
    match stored_leaf {
        // Nothing recorded yet: the next response pins the leaf.
        None => DriftVerdict::Consistent,
        // The leaf advanced, but the stored leaf is still an ancestor of the
        // current one, so the stored branch is intact and history replays.
        Some(leaf) => match current_leaf {
            Some(current) if leaf_is_on_branch(leaf, current, entries) => DriftVerdict::Consistent,
            Some(current) => DriftVerdict::Drifted(format!(
                "Session leaf {leaf} is not on the branch that ends at {current}"
            )),
            // Without a current leaf the ancestry cannot be proven; fail closed
            // instead of accepting a leaf that merely appears in the file.
            None => DriftVerdict::Drifted(format!(
                "Agent runtime did not report a current leaf to confirm the stored leaf {leaf}"
            )),
        },
    }
}

/// Identity of one live `pi` process. A turn records the owner it started on
/// and is looked up by that id, never by the chat id: a replacement process
/// serves the same chat but has a new owner, so trailing events from the old
/// process cannot land on the new turn (and vice versa).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OwnerId(u64);

static OWNER_SEQ: AtomicU64 = AtomicU64::new(0);

impl OwnerId {
    fn next() -> Self {
        Self(OWNER_SEQ.fetch_add(1, Ordering::Relaxed) + 1)
    }
}

#[cfg(test)]
impl OwnerId {
    /// A fixed id for tests that must tell two owners apart.
    pub(crate) fn test_id(raw: u64) -> Self {
        Self(raw)
    }
}

/// Everything the tasks around a process need to know about it: the spawn-time
/// configuration it serves, whether a turn is in flight, the pi session file it
/// reported, and the assistant message currently being streamed.
pub struct RuntimeState {
    pub revision: ConfigRevision,
    pub busy: bool,
    /// A `/compact` request is in flight. It owns the process exactly like a
    /// turn: another prompt or a reaper must not touch the process while pi is
    /// rewriting the session, and the request may legitimately outlast the idle
    /// window.
    pub compacting: bool,
    pub session_file: Option<PathBuf>,
    pub current_assistant: Option<String>,
    /// Set once the pipe is unusable: the process can never take another
    /// command, so `write` must fail instead of queueing into the void.
    pub dead: bool,
}

/// How long a `get_state`/`get_entries`/`compact` style request may wait for its
/// `response` before the turn fails with an explicit error.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// Correlates outgoing commands with their `response` lines by `id`. The
/// reader task owns the only stdout handle, so a request leaves a sender here
/// and the reader resolves it when the matching line arrives; an unmatched
/// response is dropped instead of failing the reader.
#[derive(Default)]
pub struct ResponseRouter {
    pending: Mutex<HashMap<String, oneshot::Sender<serde_json::Value>>>,
}

impl ResponseRouter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register interest in the response to `id` before the command is queued.
    pub fn expect(&self, id: &str) -> oneshot::Receiver<serde_json::Value> {
        let (sender, receiver) = oneshot::channel();
        lock(&self.pending).insert(id.to_string(), sender);
        receiver
    }

    /// Hand `value` to the waiter for `id`. Returns whether somebody was
    /// waiting; a response to an unknown id is ignored, not a panic.
    pub fn resolve(&self, id: &str, value: serde_json::Value) -> bool {
        let Some(sender) = lock(&self.pending).remove(id) else {
            return false;
        };
        sender.send(value).is_ok()
    }

    /// Drop every waiter, waking them with a closed channel. Called when the
    /// process stops speaking so pending requests fail instead of timing out.
    pub fn fail_all(&self) {
        lock(&self.pending).clear();
    }

    /// Forget the waiter for `id`. Called when a request gives up (timeout), so
    /// a late response is ignored and the map does not keep dead senders.
    pub fn cancel(&self, id: &str) {
        lock(&self.pending).remove(id);
    }
}

/// One live `pi --mode rpc` process plus the channels the surrounding tasks talk
/// to it over. The process outlives a single turn: it stays registered until it
/// exits, the configuration changes, the chat is closed or it goes idle.
///
/// Teardown is process-safe: dropping the last handle asks the child to exit
/// before the [`Child`] itself is dropped, and the spawn site sets
/// `kill_on_drop(true)`, so an app quit, a test or a refactor cannot leave a
/// `pi` process running behind the pool.
pub struct PiRuntime {
    pub child: Mutex<Child>,
    /// The pipe is locked across `.await` by the writer task, hence the async
    /// mutex. Nothing else writes to it: every command goes through `pending`.
    pub stdin: tokio::sync::Mutex<ChildStdin>,
    /// JSONL lines queued by [`PiPool::write`], drained front to back by the
    /// writer task. A plain `Vec` is enough: the queue is per process, and the
    /// writer is the only consumer.
    pub pending: Mutex<Vec<String>>,
    pub responses: ResponseRouter,
    pub state: Arc<Mutex<RuntimeState>>,
    pub session_dir: PathBuf,
    /// stderr lines written by the child, shared with the pump task so a spawn
    /// or transport failure can quote pi's own reason instead of only logging it.
    stderr_tail: Arc<Mutex<Vec<String>>>,
    /// The chat this process currently serves. A warm spare starts under a
    /// temporary id and is rebound to the adopting chat, so the reader must read
    /// the id from the process rather than keep a copy of its own.
    chat: Mutex<String>,
    /// Stable identity of this process; turn ownership is keyed on it.
    owner: OwnerId,
    request_seq: AtomicU64,
}

impl PiRuntime {
    pub fn new(
        child: Child,
        stdin: ChildStdin,
        revision: ConfigRevision,
        session_dir: PathBuf,
        session_id: String,
    ) -> Self {
        Self {
            child: Mutex::new(child),
            stdin: tokio::sync::Mutex::new(stdin),
            pending: Mutex::new(Vec::new()),
            responses: ResponseRouter::new(),
            state: Arc::new(Mutex::new(RuntimeState {
                revision,
                busy: false,
                compacting: false,
                session_file: None,
                current_assistant: None,
                dead: false,
            })),
            session_dir,
            stderr_tail: Arc::new(Mutex::new(Vec::new())),
            chat: Mutex::new(session_id),
            owner: OwnerId::next(),
            request_seq: AtomicU64::new(0),
        }
    }

    /// The sandbox document this process reads. It lives beside the runtime's
    /// agent dir and survives adoption of a warm spare by another chat.
    pub fn sandbox_file(&self) -> PathBuf {
        self.session_dir
            .parent()
            .map(|root| root.join("agent").join("sandbox.json"))
            .unwrap_or_else(|| self.session_dir.join("sandbox.json"))
    }

    /// The chat this process serves right now.
    pub fn chat_id(&self) -> String {
        lock(&self.chat).clone()
    }

    /// Stable identity of this process; a turn is owned by exactly one of these.
    pub fn owner_id(&self) -> OwnerId {
        self.owner
    }

    /// The stderr buffer of this process, shared with the pump that fills it.
    pub fn stderr_buffer(&self) -> Arc<Mutex<Vec<String>>> {
        self.stderr_tail.clone()
    }

    /// The last `limit` stderr lines, joined with newlines. Empty when the
    /// process wrote nothing, so callers can decide whether there is a detail
    /// worth attaching to an error.
    pub fn stderr_text(&self, limit: usize) -> String {
        let tail = lock(&self.stderr_tail);
        let start = tail.len().saturating_sub(limit);
        tail[start..].join("\n")
    }

    /// Whether the pipe failed. A dead runtime refuses new commands until the
    /// pool replaces it, so a caller cannot believe a prompt was delivered.
    pub fn is_dead(&self) -> bool {
        lock(&self.state).dead
    }

    /// Record that this process can no longer accept input and ask the child to
    /// exit, so the pool's liveness check sees the same thing `write` does.
    fn poison(&self) {
        {
            let mut state = lock(&self.state);
            state.dead = true;
        }
        let mut child = lock(&self.child);
        kill_child_tree(&mut child);
    }

    /// Re-point the process at the chat that adopted it, without a respawn.
    pub fn bind_chat(&self, session_id: &str) {
        *lock(&self.chat) = session_id.to_string();
    }

    /// A process-unique request id (`prompt-1`, `stats-2`, …). Responses are
    /// correlated on this id, so two tasks may have requests in flight.
    pub fn next_request_id(&self, prefix: &str) -> String {
        let seq = self.request_seq.fetch_add(1, Ordering::Relaxed) + 1;
        format!("{prefix}-{seq}")
    }

    /// Register a waiter for `id`; queue the command yourself afterwards.
    pub fn request_handle(&self, id: &str) -> oneshot::Receiver<serde_json::Value> {
        self.responses.expect(id)
    }

    /// Queue one JSONL line for the writer task. Deliberately synchronous: it
    /// only touches the in-memory queue, never the pipe.
    pub fn enqueue(&self, payload: &serde_json::Value) -> Result<(), AppError> {
        if self.is_dead() {
            return Err(AppError::Other(format!(
                "Agent runtime stopped accepting input for session {}",
                self.chat_id()
            )));
        }
        let mut line = serde_json::to_string(payload)?;
        line.push('\n');
        lock(&self.pending).push(line);
        Ok(())
    }
}

/// `CREATE_NO_WINDOW`: a child of a GUI app must not flash a console window.
#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Creation flags of the tree-kill helper. `std::process::Command` offers no
/// getter for the flags, so the builder and the test share this value.
#[cfg(windows)]
pub fn tree_kill_flags() -> u32 {
    CREATE_NO_WINDOW
}

/// `taskkill /F /T /PID <pid>`: `/T` walks the whole process tree, which is what
/// `cmd /C pi.cmd` needs (cmd.exe spawns node and the stdio MCP children).
#[cfg(windows)]
pub fn tree_kill_command(pid: u32) -> std::process::Command {
    use std::os::windows::process::CommandExt;

    let mut command = std::process::Command::new("taskkill");
    command
        .arg("/F")
        .arg("/T")
        .arg("/PID")
        .arg(pid.to_string())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(tree_kill_flags());
    command
}

/// Kills the whole process tree on Windows, only the child elsewhere.
///
/// `start_kill` signals the direct child only: for `cmd /C pi.cmd` that leaves
/// `node.exe` (and its MCP children) alive, still holding the stdio pipes. The
/// direct kill still runs after `taskkill`, so a helper that is missing or
/// refuses the pid never leaves the child itself running.
pub fn kill_child_tree(child: &mut tokio::process::Child) {
    #[cfg(windows)]
    if let Some(pid) = child.id() {
        // A failure cannot be returned from `Drop`; log it instead of hiding it.
        match tree_kill_command(pid).status() {
            Ok(status) if status.success() => {}
            Ok(status) => eprintln!("[g-harness] taskkill for pid {pid} exited with {status}"),
            Err(err) => eprintln!("[g-harness] taskkill for pid {pid} failed: {err}"),
        }
    }
    let _ = child.start_kill();
}

impl Drop for PiRuntime {
    fn drop(&mut self) {
        // Recover from a poisoned lock instead of skipping the kill: a panic in
        // `try_wait` must not turn into an orphaned process on app teardown.
        let mut child = self
            .child
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        kill_child_tree(&mut child);
    }
}

/// Lock a pool mutex, ignoring poisoning. A task that panicked while holding one
/// must not brick the chat for the rest of the app's life: the guarded values
/// (`Child`, the pending queue, the state flags) are not left half-updated by an
/// interrupted push or `try_wait`.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn not_running(session_id: &str) -> AppError {
    AppError::Other(format!(
        "Agent runtime is not running for session {session_id}; start a prompt first"
    ))
}

/// Drive the runtime's stdin from its queue. Spawned once per process, holds
/// only a weak reference so it stops when the pool forgets the session.
pub fn spawn_writer(runtime: &Arc<PiRuntime>) -> tauri::async_runtime::JoinHandle<()> {
    let weak = Arc::downgrade(runtime);
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(5)).await;
            let Some(runtime) = weak.upgrade() else {
                break;
            };
            let lines: Vec<String> = {
                let mut pending = lock(&runtime.pending);
                if pending.is_empty() {
                    continue;
                }
                std::mem::take(&mut *pending)
            };
            let mut failed = false;
            {
                let mut stdin = runtime.stdin.lock().await;
                for line in lines {
                    if stdin.write_all(line.as_bytes()).await.is_err()
                        || stdin.flush().await.is_err()
                    {
                        failed = true;
                        break;
                    }
                }
            }
            if failed {
                // The pipe is gone: record it on the runtime and kill the child,
                // so later `write` calls fail loudly instead of queueing into a
                // process that will never answer.
                runtime.poison();
                return;
            }
        }
    })
}

/// Send one command and await the `response` with the same `id`. The payload
/// may carry its own `id`; otherwise one is generated. A 10 s timeout turns a
/// silent process into an explicit error instead of a hung turn.
pub async fn request(
    runtime: &Arc<PiRuntime>,
    payload: serde_json::Value,
) -> Result<serde_json::Value, AppError> {
    request_with_timeout(runtime, payload, REQUEST_TIMEOUT).await
}

/// [`request`] with a caller-chosen deadline. `/compact` legitimately spends
/// far longer than 10 s summarizing a long history, so it must not be cut off
/// by the default request timeout.
pub async fn request_with_timeout(
    runtime: &Arc<PiRuntime>,
    mut payload: serde_json::Value,
    deadline: Duration,
) -> Result<serde_json::Value, AppError> {
    let id = match payload.get("id").and_then(serde_json::Value::as_str) {
        Some(id) => id.to_string(),
        None => {
            let id = runtime.next_request_id("req");
            payload["id"] = serde_json::Value::String(id.clone());
            id
        }
    };
    let receiver = runtime.request_handle(&id);
    if let Err(err) = runtime.enqueue(&payload) {
        // The command never reached the pipe. Drop the waiter too, otherwise the
        // router keeps one dead sender for every rejected request.
        runtime.responses.cancel(&id);
        return Err(err);
    }
    match tokio::time::timeout(deadline, receiver).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(_)) => {
            // The router was cleared (process stop). Drop the entry anyway, so
            // every error path leaves the router without a dead sender.
            runtime.responses.cancel(&id);
            Err(AppError::Other(format!(
                "Agent runtime stopped before answering {id}"
            )))
        }
        Err(_) => {
            // Nobody will ever resolve this id: drop the sender so the router
            // does not keep a dead entry for every timed-out request.
            runtime.responses.cancel(&id);
            Err(AppError::Other(format!(
                "Agent runtime did not answer {id} within {} s",
                deadline.as_secs()
            )))
        }
    }
}

/// Evict idle processes for as long as the app runs. Started lazily on the
/// first spawned runtime (a pool with no processes has nothing to reap), so
/// `setup` does not have to own the sweep.
pub fn ensure_reaper(pool: &Arc<PiPool>, bridge: &Arc<crate::pi_bridge::PiBridge>) {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        let pool = pool.clone();
        let bridge = bridge.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(60)).await;
                pool.reap_idle(&bridge);
            }
        });
    });
}

/// Why a chat's process cannot accept another command. The text is part of the
/// contract: `/compact` and `send_prompt` put it in the error so the user learns
/// which operation is in the way.
pub const BUSY_STREAMING: &str = "a turn is still streaming";
pub const BUSY_COMPACTING: &str = "a context compaction is running";

fn runtime_is_alive(runtime: &PiRuntime) -> bool {
    !runtime.is_dead() && matches!(lock(&runtime.child).try_wait(), Ok(None))
}

/// The live processes, one per chat, and the pool bookkeeping that decides when
/// one is evicted. `deferStart` is implicit: nothing is spawned until a runtime
/// is registered, so a chat that never sends a prompt costs no process.
#[derive(Default)]
pub struct PiPool {
    /// Never acquire `state` while holding this guard: the lock order is
    /// `state` -> `runtimes` -> per-runtime mutexes. `reap_idle` copies the
    /// victims out and releases `state` before touching this map.
    runtimes: Mutex<HashMap<String, Arc<PiRuntime>>>,
    state: Mutex<PoolState>,
    /// At most one pre-warmed process plus the id it is registered under. The
    /// slot is empty unless `pi_warm_spare` opted in. One slot means one spare
    /// for the whole app, which also honours the "at most one spare per
    /// working directory" ceiling.
    spare: Mutex<Option<(SpareKey, String)>>,
    /// `<runtime>/pi`, the parent of every per-process directory. Set once at
    /// startup so a discarded spare can remove the directory it prepared; unset
    /// in tests that never spawn a process.
    pi_root: Mutex<Option<PathBuf>>,
}

impl PiPool {
    pub fn new() -> Self {
        Self::default()
    }

    /// Take ownership of the process for `session_id` and hand back the shared
    /// handle the writer/reader tasks use. A runtime displaced by a replaced one
    /// is killed first: one live process per chat, always.
    pub fn register(&self, session_id: &str, runtime: PiRuntime) -> Arc<PiRuntime> {
        let revision = lock(&runtime.state).revision;
        let runtime = Arc::new(runtime);
        let displaced = lock(&self.runtimes).insert(session_id.to_string(), runtime.clone());
        if let Some(displaced) = displaced {
            let mut child = lock(&displaced.child);
            kill_child_tree(&mut child);
        }
        lock(&self.state).touch(session_id, revision, Instant::now());
        runtime
    }

    pub fn get(&self, session_id: &str) -> Option<Arc<PiRuntime>> {
        lock(&self.runtimes).get(session_id).cloned()
    }

    /// Decide the fate of the process slot for `session_id`: reuse the live
    /// process, start one, or replace it (exited or config changed).
    pub fn decide(&self, session_id: &str, revision: ConfigRevision, alive: bool) -> Reuse {
        lock(&self.state).decide(session_id, revision, alive)
    }

    /// A tracked runtime whose process has not exited. A process that died on its
    /// own is reported dead here but stays registered until [`Self::drop_session`],
    /// so the caller can still tell "crashed" from "never started".
    pub fn is_alive(&self, session_id: &str) -> bool {
        self.get(session_id)
            .is_some_and(|runtime| runtime_is_alive(&runtime))
    }

    /// Every chat with a process that has not exited. Invalidation falls back
    /// to this set when SQLite cannot say which sessions a change affects: a
    /// stale warm context must not survive an unreadable session list.
    pub fn live_session_ids(&self) -> Vec<String> {
        let runtimes: Vec<(String, Arc<PiRuntime>)> = lock(&self.runtimes)
            .iter()
            .map(|(session_id, runtime)| (session_id.clone(), runtime.clone()))
            .collect();
        runtimes
            .into_iter()
            .filter(|(_, runtime)| runtime_is_alive(runtime))
            .map(|(session_id, _)| session_id)
            .collect()
    }

    pub fn is_busy(&self, session_id: &str) -> bool {
        self.busy_reason(session_id).is_some()
    }

    /// Returns `true` when any live session currently has a streaming turn or compaction.
    pub fn has_any_busy(&self) -> bool {
        self.live_session_ids()
            .into_iter()
            .any(|id| self.is_busy(&id))
    }

    /// The reason [`Self::is_busy`] holds, if it does. A compaction counts as
    /// busy: pi is rewriting the session and must not get a second command.
    pub fn busy_reason(&self, session_id: &str) -> Option<&'static str> {
        let runtime = self.get(session_id)?;
        let state = lock(&runtime.state);
        if state.compacting {
            Some(BUSY_COMPACTING)
        } else if state.busy {
            Some(BUSY_STREAMING)
        } else {
            None
        }
    }

    /// Mark the chat's process as running (or no longer running) `/compact`.
    pub fn set_compacting(&self, session_id: &str, compacting: bool) {
        if let Some(runtime) = self.get(session_id) {
            lock(&runtime.state).compacting = compacting;
        }
    }

    /// Mark the chat's process as serving a turn for `assistant_message_id`.
    pub fn mark_busy(&self, session_id: &str, assistant_message_id: &str) {
        if let Some(runtime) = self.get(session_id) {
            let mut state = lock(&runtime.state);
            state.busy = true;
            state.current_assistant = Some(assistant_message_id.to_string());
        }
    }

    /// The turn is over: the process stays alive but is idle again. The idle
    /// clock starts here, not at the prompt, so a long turn is not reaped the
    /// moment it settles. An older turn that settles late must not clear the
    /// busy flag of the turn that replaced it.
    pub fn mark_settled(&self, session_id: &str, assistant_message_id: &str) {
        if let Some(runtime) = self.get(session_id) {
            let mut state = lock(&runtime.state);
            if state.current_assistant.as_deref() != Some(assistant_message_id) {
                return;
            }
            state.busy = false;
            state.current_assistant = None;
        }
        lock(&self.state).refresh(session_id, Instant::now());
    }

    /// Remember the pi session file the live process reported.
    pub fn set_session_file(&self, session_id: &str, path: Option<PathBuf>) {
        if let Some(runtime) = self.get(session_id) {
            lock(&runtime.state).session_file = path;
        }
    }

    /// Evict the chat's process now: remove the entry, ask the process to exit
    /// and drop the bookkeeping. Evicting a chat that has no process is a no-op,
    /// so callers may fire this on `delete_session` without checking first.
    pub fn drop_session(&self, session_id: &str) {
        let runtime = lock(&self.runtimes).remove(session_id);
        if let Some(runtime) = runtime {
            let mut child = lock(&runtime.child);
            kill_child_tree(&mut child);
        }
        lock(&self.state).forget(session_id);
    }

    /// Drop every process idle for at least [`idle_timeout`] and not in the
    /// middle of a turn.
    pub fn reap_idle(&self, bridge: &crate::pi_bridge::PiBridge) {
        let now = Instant::now();
        // Snapshot under `state` and release it before touching `runtimes` or
        // any per-runtime lock; nothing here nests the two pool mutexes.
        let expired = { lock(&self.state).expired(now, idle_timeout(), &|_| false) };
        for session_id in expired {
            let _ = self.drop_session_if_idle(&session_id, bridge);
        }
    }

    /// Evict an idle session, re-checking `busy` while holding the chat's setup
    /// lock — the same mutex `send`/`compact` hold across "decide → claim → mark
    /// busy". Without it a `send` that reused the process could mark it busy
    /// between the check and the kill, and the turn would die mid-stream. If the
    /// lock is taken or a turn is active, the process stays alive and returns
    /// `false`; the next turn's `ConfigRevision` check handles any respawn.
    pub fn drop_session_if_idle(
        &self,
        session_id: &str,
        bridge: &crate::pi_bridge::PiBridge,
    ) -> bool {
        let setup = bridge.setup_lock(session_id);
        let Ok(_setup) = setup.try_lock() else {
            return false;
        };
        if self.is_busy(session_id) || !self.is_alive(session_id) {
            return false;
        }
        self.drop_session(session_id);
        true
    }

    /// Queue one JSONL command for `session_id`.
    ///
    /// Deliberately synchronous: Tauri commands call this off the async runtime,
    /// and the writer task drains [`PiRuntime::pending`] between turns. Nothing is
    /// invented when no process is running — the caller gets an error and the chat
    /// has to start a prompt first.
    pub fn write(&self, session_id: &str, payload: &serde_json::Value) -> Result<(), AppError> {
        let Some(runtime) = self.get(session_id) else {
            return Err(not_running(session_id));
        };
        // A registered runtime whose process exited or whose pipe failed would
        // accept the line and never answer it; surface that as the same error
        // instead of hanging.
        if runtime.is_dead() || !matches!(lock(&runtime.child).try_wait(), Ok(None)) {
            return Err(not_running(session_id));
        }
        runtime.enqueue(payload)?;
        // A queued command is a use: refresh `last_used` so an actively driven
        // chat is not reaped for idleness right after a long turn. Re-read the
        // registration first: a concurrent `drop_session` may have removed it,
        // and `refresh` never recreates the entry, so this cannot resurrect
        // bookkeeping without a process.
        let still_registered = self
            .get(session_id)
            .is_some_and(|current| Arc::ptr_eq(&current, &runtime));
        if still_registered {
            lock(&self.state).refresh(session_id, Instant::now());
        }
        Ok(())
    }

    /// The pi session file the live process reported, if any.
    pub fn runtime_session_file(&self, session_id: &str) -> Option<PathBuf> {
        let runtime = self.get(session_id)?;
        let session_file = lock(&runtime.state).session_file.clone();
        session_file
    }

    /// Remember where per-process directories live (`<runtime>/pi`), so a
    /// discarded spare can remove the directory it prepared.
    pub fn set_pi_root(&self, root: PathBuf) {
        *lock(&self.pi_root) = Some(root);
    }

    /// Remove the private directory of a spare whose process is gone. Best
    /// effort: leftover temp files are junk, never a reason to fail the caller.
    fn discard_spare_dir(&self, spare_id: &str) {
        let Some(root) = lock(&self.pi_root).clone() else {
            return;
        };
        let dir = root.join(safe_session_key(spare_id));
        if !dir.exists() {
            return;
        }
        if let Err(err) = std::fs::remove_dir_all(&dir) {
            eprintln!(
                "[g-harness] spare directory {} was not removed: {err}",
                dir.display()
            );
        }
    }

    /// Kill an unused spare and remove its directory. Only a spare may be
    /// discarded this way: a chat's directory outlives its process because the
    /// pi session file inside it is the chat's history.
    pub fn discard_spare(&self, spare_id: &str) {
        self.drop_session(spare_id);
        self.discard_spare_dir(spare_id);
    }

    /// Remember `session_id` as the one warm spare, for `key`. Any previous
    /// spare is killed: the slot holds at most one process. The runtime itself
    /// lives in `runtimes` under `session_id` until it is adopted or dropped.
    pub fn set_spare(&self, key: SpareKey, session_id: String) {
        let previous = lock(&self.spare).replace((key, session_id.clone()));
        if let Some((_, previous_id)) = previous {
            if previous_id != session_id {
                self.discard_spare(&previous_id);
            }
        }
    }

    /// Whether a live spare is already tracked. A spare whose process died is
    /// forgotten here, so the next settle can start a fresh one instead of the
    /// slot blocking it forever.
    pub fn has_spare(&self) -> bool {
        let stale = {
            let slot = lock(&self.spare);
            match slot.as_ref() {
                None => return false,
                Some((_, session_id)) if self.is_alive(session_id) => return true,
                Some((_, session_id)) => session_id.clone(),
            }
        };
        lock(&self.spare).take();
        self.discard_spare(&stale);
        false
    }

    /// Hand out the spare if it was prepared for exactly `working_dir` and
    /// `revision` and its process is still idle and alive. A spare that does not
    /// match is killed rather than kept around: silently serving a "close
    /// enough" spare is exactly what the pool must not do.
    pub fn take_spare(&self, working_dir: &Path, revision: ConfigRevision) -> Option<String> {
        let (key, session_id) = lock(&self.spare).take()?;
        if spare_matches(&key, working_dir, revision)
            && self.is_alive(&session_id)
            && !self.is_busy(&session_id)
        {
            return Some(session_id);
        }
        self.discard_spare(&session_id);
        None
    }

    /// Kill the warm spare, if any. Called when the setting is turned off, when
    /// the chat the spare was prepared for is deleted, and on app exit. A spare
    /// whose key stops matching is killed by [`Self::take_spare`] instead.
    pub fn drop_spare(&self) {
        let Some((_, session_id)) = lock(&self.spare).take() else {
            return;
        };
        self.discard_spare(&session_id);
    }

    /// Kill every tracked process and clear the bookkeeping. Called from the app
    /// exit hook: after it returns, no `pi` child started by this pool is alive.
    pub fn drop_all(&self) {
        // Take the map first and release its guard before touching `state`, to
        // keep the documented `state` -> `runtimes` lock order.
        let runtimes = std::mem::take(&mut *lock(&self.runtimes));
        // Clear the spare slot before killing, so a reader that settles during
        // teardown cannot see a half-dropped pool as a warm spare.
        let spare_id = lock(&self.spare).take().map(|(_, session_id)| session_id);
        for (_, runtime) in runtimes {
            let mut child = lock(&runtime.child);
            kill_child_tree(&mut child);
        }
        if let Some(spare_id) = spare_id {
            self.discard_spare_dir(&spare_id);
        }
        *lock(&self.state) = PoolState::default();
    }

    /// Move a live runtime from the id it was registered under to another,
    /// without killing it. Used when a warm spare is handed to a real chat: the
    /// process and its reader keep running, only the chat binding changes.
    pub fn rebind(&self, from: &str, to: &str) {
        if from == to {
            return;
        }
        let Some(runtime) = lock(&self.runtimes).remove(from) else {
            return;
        };
        let revision = lock(&runtime.state).revision;
        runtime.bind_chat(to);
        let displaced = lock(&self.runtimes).insert(to.to_string(), runtime);
        if let Some(displaced) = displaced {
            let mut child = lock(&displaced.child);
            kill_child_tree(&mut child);
        }
        let mut state = lock(&self.state);
        state.forget(from);
        state.touch(to, revision, Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_clone<'a>(base: &RevisionInputs<'a>) -> RevisionInputs<'a> {
        *base
    }

    #[test]
    fn revision_changes_with_every_spawn_time_input() {
        let folders = vec!["C:/work".to_string()];
        let builtin = vec!["analyze_file".to_string()];
        let base = RevisionInputs {
            connection_id: "conn-1",
            provider: "ollama",
            base_url: "http://127.0.0.1:11434/v1",
            protocol: "openai-completions",
            api_key: "secret-a",
            model_id: "gpt-4.1",
            thinking_level: "medium",
            execution_mode: "smart",
            goal: Some("ship it"),
            builtin_ids: &builtin,
            project_folders: &folders,
            mcp_json: "{\"mcpServers\":{}}",
            rules_text: "be terse",
            skills_fingerprint: "a|1",
            prompts_fingerprint: "p|1",
        };
        let original = config_revision(&base);
        assert_eq!(original, config_revision(&base));

        let variants = [
            RevisionInputs {
                connection_id: "conn-2",
                ..base_clone(&base)
            },
            RevisionInputs {
                provider: "openai",
                ..base_clone(&base)
            },
            RevisionInputs {
                base_url: "https://api.example.com/v1",
                ..base_clone(&base)
            },
            RevisionInputs {
                protocol: "anthropic-messages",
                ..base_clone(&base)
            },
            RevisionInputs {
                api_key: "secret-b",
                ..base_clone(&base)
            },
            RevisionInputs {
                model_id: "gpt-5",
                ..base_clone(&base)
            },
            RevisionInputs {
                thinking_level: "high",
                ..base_clone(&base)
            },
            RevisionInputs {
                execution_mode: "auto",
                ..base_clone(&base)
            },
            RevisionInputs {
                goal: None,
                ..base_clone(&base)
            },
            RevisionInputs {
                mcp_json: "{\"mcpServers\":{\"x\":{}}}",
                ..base_clone(&base)
            },
            RevisionInputs {
                rules_text: "be verbose",
                ..base_clone(&base)
            },
            RevisionInputs {
                skills_fingerprint: "a|2",
                ..base_clone(&base)
            },
            RevisionInputs {
                prompts_fingerprint: "p|2",
                ..base_clone(&base)
            },
        ];
        for variant in variants {
            assert_ne!(original, config_revision(&variant));
        }
    }

    #[test]
    fn revision_changes_when_the_connection_endpoint_changes() {
        let folders = vec![];
        let builtin = vec![];
        let base = RevisionInputs {
            connection_id: "conn-1",
            provider: "ollama",
            base_url: "http://127.0.0.1:11434/v1",
            protocol: "openai-completions",
            api_key: "secret-a",
            model_id: "m",
            thinking_level: "medium",
            execution_mode: "smart",
            goal: None,
            builtin_ids: &builtin,
            project_folders: &folders,
            mcp_json: "",
            rules_text: "",
            skills_fingerprint: "",
            prompts_fingerprint: "",
        };
        let moved = RevisionInputs {
            base_url: "https://api.example.com/v1",
            ..base
        };
        assert_ne!(config_revision(&base), config_revision(&moved));
        // The key is compared by fingerprint, so two different secrets must not
        // collapse into the same revision.
        let rekeyed = RevisionInputs {
            api_key: "secret-b",
            ..base
        };
        assert_ne!(config_revision(&base), config_revision(&rekeyed));
    }

    #[test]
    fn revision_distinguishes_folder_and_builtin_lists() {
        let a = vec!["C:/a".to_string(), "C:/b".to_string()];
        let b = vec!["C:/b".to_string(), "C:/a".to_string()];
        let builtin = vec![];
        let base = RevisionInputs {
            connection_id: "conn-1",
            provider: "ollama",
            base_url: "http://127.0.0.1:11434/v1",
            protocol: "openai-completions",
            api_key: "",
            model_id: "m",
            thinking_level: "off",
            execution_mode: "smart",
            goal: None,
            builtin_ids: &builtin,
            project_folders: &a,
            mcp_json: "",
            rules_text: "",
            skills_fingerprint: "",
            prompts_fingerprint: "",
        };
        let reordered = RevisionInputs {
            project_folders: &b,
            ..base
        };
        assert_ne!(config_revision(&base), config_revision(&reordered));
    }

    #[test]
    fn revision_distinguishes_builtin_list_contents_and_order() {
        let folders = vec!["C:/work".to_string()];
        let first = vec!["analyze_file".to_string(), "list_files".to_string()];
        let different = vec!["analyze_file".to_string(), "grep_project".to_string()];
        let reordered = vec!["list_files".to_string(), "analyze_file".to_string()];
        let base = RevisionInputs {
            connection_id: "conn-1",
            provider: "ollama",
            base_url: "http://127.0.0.1:11434/v1",
            protocol: "openai-completions",
            api_key: "",
            model_id: "m",
            thinking_level: "off",
            execution_mode: "smart",
            goal: None,
            builtin_ids: &first,
            project_folders: &folders,
            mcp_json: "",
            rules_text: "",
            skills_fingerprint: "",
            prompts_fingerprint: "",
        };
        let original = config_revision(&base);
        let changed_contents = RevisionInputs {
            builtin_ids: &different,
            ..base
        };
        assert_ne!(original, config_revision(&changed_contents));
        let changed_order = RevisionInputs {
            builtin_ids: &reordered,
            ..base
        };
        assert_ne!(original, config_revision(&changed_order));
    }

    #[test]
    fn bootstrap_creates_session_when_history_is_empty() {
        let runtime = Path::new("C:/rt");
        let plan = bootstrap_plan(runtime, "s1", None, false).expect("create");
        assert_eq!(
            plan,
            Bootstrap::Create {
                session_id: "s1".into(),
                session_dir: runtime.join("chats").join("s1").join("sessions"),
            }
        );
        // The chat id is sanitized so it cannot escape `<runtime>/chats`.
        assert_eq!(
            session_dir(runtime, "../evil/id"),
            runtime.join("chats").join("---evil-id").join("sessions")
        );
    }

    #[test]
    fn bootstrap_attaches_when_session_file_exists() {
        let dir = std::env::temp_dir().join(format!("gh-boot-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let file = dir.join("session.jsonl");
        std::fs::write(&file, "{\"type\":\"session\"}\n").expect("file");
        let plan = bootstrap_plan(Path::new("C:/rt"), "s1", Some(file.to_str().unwrap()), true)
            .expect("attach");
        assert_eq!(plan, Bootstrap::Attach { path: file });
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn bootstrap_fails_when_a_settled_turn_lost_its_session_file() {
        let err = bootstrap_plan(Path::new("C:/rt"), "s1", None, true).expect_err("legacy");
        let message = err.to_string();
        assert!(message.contains("start a new chat"), "{message}");
        assert!(message.contains("search_sessions"), "{message}");
    }

    #[test]
    fn bootstrap_fails_when_stored_path_is_gone_after_a_settled_turn() {
        // A path under a fresh temp subdir that is never created.
        let gone = std::env::temp_dir()
            .join(format!("gh-gone-{}", uuid::Uuid::new_v4()))
            .join("session.jsonl");
        let err = bootstrap_plan(Path::new("C:/rt"), "s1", Some(gone.to_str().unwrap()), true)
            .expect_err("missing");
        assert!(err.to_string().contains("start a new chat"));
    }

    #[test]
    fn stale_session_path_without_a_settled_turn_starts_a_fresh_session() {
        // pi creates its session file lazily: a chat whose first turn died
        // before any entry reached disk has SQLite rows but no file, and must be
        // retryable instead of bricked.
        let gone = std::env::temp_dir()
            .join(format!("gh-gone-{}", uuid::Uuid::new_v4()))
            .join("session.jsonl");
        let plan = bootstrap_plan(
            Path::new("C:/rt"),
            "s1",
            Some(gone.to_str().unwrap()),
            false,
        )
        .expect("create");
        assert_eq!(
            plan,
            Bootstrap::Create {
                session_id: "s1".into(),
                session_dir: Path::new("C:/rt").join("chats").join("s1").join("sessions"),
            }
        );
    }

    #[test]
    fn blank_stored_path_is_treated_as_absent() {
        let runtime = Path::new("C:/rt");
        let plan = bootstrap_plan(runtime, "s1", Some("  "), false).expect("create");
        assert_eq!(
            plan,
            Bootstrap::Create {
                session_id: "s1".into(),
                session_dir: runtime.join("chats").join("s1").join("sessions"),
            }
        );
        let err = bootstrap_plan(runtime, "s1", Some(""), true).expect_err("legacy");
        assert_eq!(err.to_string(), LEGACY_SESSION_MESSAGE);
    }

    #[test]
    fn reuses_live_process_with_same_revision() {
        let mut state = PoolState::default();
        state.touch("s1", ConfigRevision(7), Instant::now());
        assert_eq!(state.decide("s1", ConfigRevision(7), true), Reuse::Keep);
    }

    #[test]
    fn restarts_when_revision_changes_or_process_died() {
        let mut state = PoolState::default();
        state.touch("s1", ConfigRevision(7), Instant::now());
        assert_eq!(
            state.decide("s1", ConfigRevision(8), true),
            Reuse::Restart(RestartReason::RevisionChanged)
        );
        assert_eq!(
            state.decide("s1", ConfigRevision(7), false),
            Reuse::Restart(RestartReason::ProcessExited)
        );
        assert_eq!(
            state.decide("s2", ConfigRevision(7), true),
            Reuse::Start(StartReason::Cold)
        );
    }

    #[test]
    fn warm_spare_is_off_unless_explicitly_enabled() {
        assert!(!warm_spare_enabled(None));
        assert!(!warm_spare_enabled(Some("0")));
        assert!(!warm_spare_enabled(Some("")));
        assert!(warm_spare_enabled(Some("1")));
        assert!(warm_spare_enabled(Some("true")));
        assert!(warm_spare_enabled(Some("TRUE")));
    }

    #[test]
    fn spare_is_invalidated_by_revision_or_directory() {
        let spare = SpareKey {
            working_dir: PathBuf::from("C:/p"),
            revision: ConfigRevision(3),
        };
        assert!(spare_matches(&spare, Path::new("C:/p"), ConfigRevision(3)));
        assert!(!spare_matches(&spare, Path::new("C:/p"), ConfigRevision(4)));
        assert!(!spare_matches(&spare, Path::new("C:/q"), ConfigRevision(3)));
    }

    #[test]
    fn idle_expiry_skips_busy_sessions() {
        let mut state = PoolState::default();
        let now = Instant::now();
        state.touch("idle", ConfigRevision(1), now);
        state.touch("busy", ConfigRevision(1), now);
        state.age("idle", Duration::from_secs(1000), now);
        state.age("busy", Duration::from_secs(1000), now);
        let victims = state.expired(now, Duration::from_secs(900), &|id| id == "busy");
        assert_eq!(victims, vec!["idle".to_string()]);
    }

    #[test]
    fn expired_sessions_come_out_sorted_for_deterministic_eviction() {
        let mut state = PoolState::default();
        let now = Instant::now();
        for id in ["idle", "aaa", "busy"] {
            state.touch(id, ConfigRevision(1), now);
            state.age(id, Duration::from_secs(1000), now);
        }
        let victims = state.expired(now, Duration::from_secs(900), &|id| id == "busy");
        assert_eq!(victims, vec!["aaa".to_string(), "idle".to_string()]);
    }

    #[test]
    fn idle_override_falls_back_to_default_when_unset_zero_or_invalid() {
        assert_eq!(idle_secs(None), DEFAULT_IDLE_SECS);
        assert_eq!(idle_secs(Some(" 42 ")), 42);
        assert_eq!(idle_secs(Some("0")), DEFAULT_IDLE_SECS);
        assert_eq!(idle_secs(Some("-5")), DEFAULT_IDLE_SECS);
        assert_eq!(idle_secs(Some("soon")), DEFAULT_IDLE_SECS);
    }

    /// A linear `a <- b <- c` chain with `ids[0]` as the root.
    fn chain(ids: &[&str]) -> Vec<EntryLink> {
        ids.iter()
            .enumerate()
            .map(|(index, id)| EntryLink {
                id: (*id).to_string(),
                parent_id: index.checked_sub(1).map(|prev| ids[prev].to_string()),
            })
            .collect()
    }

    #[test]
    fn drift_accepts_an_ancestor_but_rejects_a_sibling_branch() {
        let expected = Path::new("C:/rt/pi/s1/sessions/x.jsonl");
        let mut entries = chain(&["a", "b", "c"]);
        // `x` is a sibling of `b`: it exists in the file, but not on c's branch.
        entries.push(EntryLink {
            id: "x".to_string(),
            parent_id: Some("a".to_string()),
        });
        let actual = Some("C:/rt/pi/s1/sessions/x.jsonl");
        assert_eq!(
            drift_verdict(expected, actual, Some("a"), Some("c"), &entries),
            DriftVerdict::Consistent
        );
        assert_eq!(
            drift_verdict(expected, actual, Some("c"), Some("c"), &entries),
            DriftVerdict::Consistent
        );
        assert!(matches!(
            drift_verdict(expected, actual, Some("x"), Some("c"), &entries),
            DriftVerdict::Drifted(_)
        ));
        assert!(matches!(
            drift_verdict(expected, actual, Some("zzz"), Some("c"), &entries),
            DriftVerdict::Drifted(_)
        ));
        assert!(matches!(
            drift_verdict(
                expected,
                Some("C:/other.jsonl"),
                Some("a"),
                Some("c"),
                &entries
            ),
            DriftVerdict::Drifted(_)
        ));
    }

    #[test]
    fn drift_fails_closed_when_no_current_leaf_is_reported() {
        let expected = Path::new("C:/rt/pi/s1/sessions/x.jsonl");
        let entries = chain(&["a", "b"]);
        assert!(matches!(
            drift_verdict(
                expected,
                Some("C:/rt/pi/s1/sessions/x.jsonl"),
                Some("a"),
                None,
                &entries
            ),
            DriftVerdict::Drifted(_)
        ));
    }

    #[test]
    fn drift_is_consistent_before_the_first_leaf_is_recorded() {
        let expected = Path::new("C:/rt/pi/s1/sessions/x.jsonl");
        assert_eq!(
            drift_verdict(
                expected,
                Some("C:/rt/pi/s1/sessions/x.jsonl"),
                None,
                None,
                &[]
            ),
            DriftVerdict::Consistent
        );
    }

    #[test]
    fn pool_reports_no_runtime_before_the_first_prompt() {
        let pool = PiPool::new();
        assert!(!pool.is_alive("s1"));
        assert!(!pool.is_busy("s1"));
        assert!(pool
            .write("s1", &serde_json::json!({"type":"abort"}))
            .is_err());
        assert!(pool.runtime_session_file("s1").is_none());
        pool.drop_session("s1"); // must not panic on a missing session
    }

    #[test]
    fn writing_without_a_runtime_names_the_session_and_the_fix() {
        // The exact wording is part of the contract: the UI shows it verbatim.
        let pool = PiPool::new();
        let message = pool
            .write("s1", &serde_json::json!({"type": "abort"}))
            .expect_err("no runtime")
            .to_string();
        assert_eq!(
            message,
            "Agent runtime is not running for session s1; start a prompt first"
        );
    }

    #[tokio::test]
    async fn resolves_a_pending_response_by_id() {
        let router = ResponseRouter::new();
        let receiver = router.expect("a");
        assert!(router.resolve("a", serde_json::json!({"ok": true})));
        assert_eq!(
            receiver.await.expect("response"),
            serde_json::json!({"ok": true})
        );
        // A reply with no waiting request is dropped, not a panic.
        assert!(!router.resolve("missing", serde_json::json!({"ok": false})));
    }

    #[tokio::test]
    async fn a_cancelled_waiter_is_forgotten_so_a_late_response_is_ignored() {
        let router = ResponseRouter::new();
        let receiver = router.expect("a");
        router.cancel("a");
        assert!(receiver.await.is_err(), "the waiter is woken as cancelled");
        assert!(
            !router.resolve("a", serde_json::json!({"ok": true})),
            "a late response finds no waiter"
        );
    }

    /// A child that lives long enough to be observed, on either platform.
    fn idle_runtime(session_id: &str, revision: ConfigRevision) -> PiRuntime {
        use std::process::Stdio;
        #[cfg(windows)]
        let mut command = {
            let mut command = tokio::process::Command::new("cmd");
            command
                .arg("/C")
                .arg("ping")
                .arg("-n")
                .arg("30")
                .arg("127.0.0.1");
            command
        };
        #[cfg(not(windows))]
        let mut command = {
            let mut command = tokio::process::Command::new("sleep");
            command.arg("30");
            command
        };
        #[cfg(windows)]
        command.creation_flags(CREATE_NO_WINDOW);
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("spawn idle child");
        let stdin = child.stdin.take().expect("stdin");
        PiRuntime::new(
            child,
            stdin,
            revision,
            PathBuf::from("C:/rt/pi/s1/sessions"),
            session_id.to_string(),
        )
    }

    #[tokio::test]
    async fn live_session_ids_reports_only_running_chats() {
        let pool = PiPool::new();
        assert!(pool.live_session_ids().is_empty());
        pool.register("s1", idle_runtime("s1", ConfigRevision(1)));
        assert_eq!(pool.live_session_ids(), vec!["s1".to_string()]);
        pool.drop_session("s1");
        assert!(pool.live_session_ids().is_empty());
    }

    #[tokio::test]
    async fn compacting_runtime_reports_busy() {
        let pool = PiPool::new();
        pool.register("s1", idle_runtime("s1", ConfigRevision(1)));
        assert!(!pool.is_busy("s1"), "a fresh process is idle");

        pool.set_compacting("s1", true);
        assert!(
            pool.is_busy("s1"),
            "a compaction occupies the process like a turn"
        );
        assert_eq!(pool.busy_reason("s1"), Some(BUSY_COMPACTING));

        // A turn streaming beside the compaction still owns the slot after it.
        pool.mark_busy("s1", "assistant-1");
        pool.set_compacting("s1", false);
        assert!(pool.is_busy("s1"), "the streaming turn keeps the chat busy");
        assert_eq!(pool.busy_reason("s1"), Some(BUSY_STREAMING));

        pool.mark_settled("s1", "assistant-1");
        assert!(!pool.is_busy("s1"));
        assert_eq!(pool.busy_reason("s1"), None);
        pool.drop_session("s1");
    }

    #[cfg(windows)]
    fn ping_runtime(session_id: &str, revision: ConfigRevision) -> PiRuntime {
        use std::process::Stdio;
        let mut child = tokio::process::Command::new("cmd")
            .arg("/C")
            .arg("ping")
            .arg("-n")
            .arg("10")
            .arg("127.0.0.1")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("spawn ping");
        let stdin = child.stdin.take().expect("stdin");
        PiRuntime::new(
            child,
            stdin,
            revision,
            PathBuf::from("C:/rt/pi/s1/sessions"),
            session_id.to_string(),
        )
    }

    /// Poll `try_wait` so a `start_kill` that is still in flight on Windows is
    /// not mistaken for a live process.
    #[cfg(windows)]
    async fn wait_for_exit(runtime: &Arc<PiRuntime>) -> bool {
        for _ in 0..200 {
            if matches!(lock(&runtime.child).try_wait(), Ok(Some(_))) {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        false
    }

    #[cfg(windows)]
    #[test]
    fn tree_kill_command_names_the_pid_and_silences_the_window() {
        let command = tree_kill_command(4321);
        assert_eq!(command.get_program(), std::ffi::OsStr::new("taskkill"));
        let args: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert!(args.iter().any(|arg| arg == "/F"), "{args:?}");
        assert!(args.iter().any(|arg| arg == "/T"), "{args:?}");
        assert!(args.iter().any(|arg| arg == "/PID"), "{args:?}");
        assert!(args.iter().any(|arg| arg == "4321"), "{args:?}");
        // `Command` exposes no getter for creation flags, so the helper that
        // builds them is the accessible proof the child stays windowless.
        assert_eq!(
            tree_kill_flags() & CREATE_NO_WINDOW,
            CREATE_NO_WINDOW,
            "taskkill must not flash a console window"
        );
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn killing_a_child_tree_leaves_no_grandchild() {
        use std::process::Stdio;
        // `cmd /C ping` is the shape of `cmd /C pi.cmd`: cmd.exe holds a live
        // grandchild, and a bare start_kill would leave it running.
        let mut child = tokio::process::Command::new("cmd")
            .arg("/C")
            .arg("ping")
            .arg("-n")
            .arg("30")
            .arg("127.0.0.1")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .kill_on_drop(true)
            .spawn()
            .expect("spawn ping");
        kill_child_tree(&mut child);
        let exited = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
        assert!(
            exited.is_ok(),
            "the whole tree must exit within 5 s of the kill"
        );
        assert!(
            matches!(child.try_wait(), Ok(Some(_))),
            "the killed process is reaped, not merely signalled"
        );
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_registered_child_accepts_writes_and_is_killed_on_replace_and_drop() {
        let pool = PiPool::new();
        pool.register("s1", ping_runtime("s1", ConfigRevision(1)));
        assert!(pool.is_alive("s1"), "the long-lived child must be alive");

        pool.write("s1", &serde_json::json!({"type": "abort"}))
            .expect("write queues on a live child");
        let first = pool.get("s1").expect("runtime");
        {
            let pending = lock(&first.pending);
            assert_eq!(pending.len(), 1, "exactly one line is queued");
            assert!(pending[0].ends_with('\n'), "JSONL ends with a newline");
        }

        // Replacing the runtime kills the process it displaced.
        pool.register("s1", ping_runtime("s1", ConfigRevision(1)));
        assert!(
            wait_for_exit(&first).await,
            "the displaced child must stop, not leak"
        );
        assert!(
            pool.is_alive("s1"),
            "the replacement keeps the session alive"
        );

        pool.drop_session("s1");
        assert!(pool.get("s1").is_none(), "drop removes the registration");
        assert!(!pool.is_alive("s1"), "drop kills the child");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_mismatched_spare_is_killed_instead_of_served() {
        let pool = PiPool::new();
        pool.register("spare-1", ping_runtime("spare-1", ConfigRevision(2)));
        pool.set_spare(
            SpareKey {
                working_dir: PathBuf::from("C:/p"),
                revision: ConfigRevision(2),
            },
            "spare-1".to_string(),
        );
        assert!(pool.has_spare());
        let spare = pool.get("spare-1").expect("spare runtime");

        assert!(pool
            .take_spare(Path::new("C:/other"), ConfigRevision(2))
            .is_none());
        assert!(
            wait_for_exit(&spare).await,
            "a spare that does not match must die instead of lingering"
        );
        assert!(pool.get("spare-1").is_none(), "the slot is cleared");
        assert!(!pool.has_spare());
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_matching_spare_is_handed_out_and_rebound_without_a_kill() {
        let pool = PiPool::new();
        pool.register("spare-1", ping_runtime("spare-1", ConfigRevision(2)));
        pool.set_spare(
            SpareKey {
                working_dir: PathBuf::from("C:/p"),
                revision: ConfigRevision(2),
            },
            "spare-1".to_string(),
        );
        let spare = pool.get("spare-1").expect("spare runtime");

        let handed = pool
            .take_spare(Path::new("C:/p"), ConfigRevision(2))
            .expect("the spare matches");
        assert_eq!(handed, "spare-1");
        assert!(!pool.has_spare(), "the slot is consumed once");

        pool.rebind("spare-1", "chat-1");
        assert!(pool.get("spare-1").is_none(), "the old key is gone");
        let rebound = pool.get("chat-1").expect("rebound runtime");
        assert_eq!(rebound.chat_id(), "chat-1");
        assert!(
            matches!(lock(&spare.child).try_wait(), Ok(None)),
            "rebinding must keep the process alive"
        );
        assert_eq!(
            pool.decide("chat-1", ConfigRevision(2), true),
            Reuse::Keep,
            "the adopted process serves the chat at its revision"
        );
        pool.drop_session("chat-1");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn the_spare_slot_holds_at_most_one_process() {
        let pool = PiPool::new();
        pool.register("spare-1", ping_runtime("spare-1", ConfigRevision(2)));
        let first = pool.get("spare-1").expect("first spare");
        pool.set_spare(
            SpareKey {
                working_dir: PathBuf::from("C:/p"),
                revision: ConfigRevision(2),
            },
            "spare-1".to_string(),
        );
        pool.register("spare-2", ping_runtime("spare-2", ConfigRevision(2)));
        pool.set_spare(
            SpareKey {
                working_dir: PathBuf::from("C:/q"),
                revision: ConfigRevision(2),
            },
            "spare-2".to_string(),
        );
        assert!(
            wait_for_exit(&first).await,
            "the replaced spare must not leak"
        );
        assert!(pool.is_alive("spare-2"));
        pool.drop_spare();
        assert!(!pool.has_spare());
        assert!(!pool.is_alive("spare-2"), "drop_spare kills the process");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn dropping_everything_kills_every_process_and_clears_the_spare_slot() {
        let pool = PiPool::new();
        pool.register("chat-1", ping_runtime("chat-1", ConfigRevision(2)));
        pool.register("spare-1", ping_runtime("spare-1", ConfigRevision(2)));
        pool.set_spare(
            SpareKey {
                working_dir: PathBuf::from("C:/p"),
                revision: ConfigRevision(2),
            },
            "spare-1".to_string(),
        );
        let chat = pool.get("chat-1").expect("chat runtime");
        let spare = pool.get("spare-1").expect("spare runtime");

        pool.drop_all();

        assert!(pool.get("chat-1").is_none(), "no chat process is left");
        assert!(pool.get("spare-1").is_none(), "no spare is left");
        assert!(!pool.has_spare(), "the spare slot is cleared");
        assert!(wait_for_exit(&chat).await, "the chat child must stop");
        assert!(wait_for_exit(&spare).await, "the spare child must stop");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn settling_an_older_turn_does_not_clear_a_newer_one() {
        let pool = PiPool::new();
        pool.register("s1", ping_runtime("s1", ConfigRevision(1)));
        pool.mark_busy("s1", "older");
        pool.mark_busy("s1", "newer");
        pool.mark_settled("s1", "older");
        assert!(
            pool.is_busy("s1"),
            "a late settle of the previous turn must not mark the chat idle"
        );
        pool.mark_settled("s1", "newer");
        assert!(!pool.is_busy("s1"), "the owning turn settles the chat");
        pool.drop_session("s1");
    }

    #[cfg(windows)]
    #[test]
    fn drift_compares_session_paths_like_windows_does() {
        let expected = Path::new("C:/rt/pi/s1/sessions/x.jsonl");
        let entries = chain(&["a"]);
        // Same file, echoed by pi with backslashes and a different letter case.
        assert_eq!(
            drift_verdict(
                expected,
                Some("c:\\RT\\pi\\s1\\sessions\\x.jsonl"),
                Some("a"),
                Some("a"),
                &entries
            ),
            DriftVerdict::Consistent
        );
        // A different file in the same directory is still drift.
        assert!(matches!(
            drift_verdict(
                expected,
                Some("C:/rt/pi/s1/sessions/y.jsonl"),
                Some("a"),
                Some("a"),
                &entries
            ),
            DriftVerdict::Drifted(_)
        ));
        // A missing reported path stays fail-closed.
        assert!(matches!(
            drift_verdict(expected, None, Some("a"), Some("a"), &entries),
            DriftVerdict::Drifted(_)
        ));
    }
}

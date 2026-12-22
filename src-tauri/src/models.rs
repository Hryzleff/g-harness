use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

pub const API_PROTOCOLS: [&str; 4] = [
    "openai-completions",
    "openai-responses",
    "anthropic-messages",
    "google-generative-ai",
];

/// Normalizes stored protocol values to a supported protocol.
/// Unknown values fall back to OpenAI Chat Completions instead of breaking startup.
pub fn normalize_api_protocol(value: &str) -> &'static str {
    let trimmed = value.trim();
    API_PROTOCOLS
        .iter()
        .copied()
        .find(|protocol| *protocol == trimmed)
        .unwrap_or("openai-completions")
}

/// Native thinking levels accepted by `pi --thinking`.
pub const THINKING_LEVELS: [&str; 6] = ["off", "minimal", "low", "medium", "high", "xhigh"];
pub const EXECUTION_MODES: [&str; 4] = ["readonly", "manual", "smart", "auto"];

pub fn default_thinking_level() -> String {
    "medium".to_string()
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum ModelIdRepr {
    Id(String),
    Entry { id: String },
}

/// Reads the current string array and the temporary `{ id }` objects that an
/// intermediate build may have written to `models_json`.
pub fn parse_model_ids(raw: &str) -> Vec<String> {
    serde_json::from_str::<Vec<ModelIdRepr>>(raw)
        .unwrap_or_default()
        .into_iter()
        .map(|repr| match repr {
            ModelIdRepr::Id(id) => id,
            ModelIdRepr::Entry { id } => id,
        })
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
        .collect()
}

pub fn default_execution_mode() -> String {
    "smart".to_string()
}

/// What a provider or `pi` says about one model. Every field is optional:
/// `None` means "not reported", never a guessed value.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelMetadata {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vision: Option<bool>,
    /// Which endpoint shape produced this entry (`openrouter`, `ollama-api-show`, ...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Presence means the discovery was attempted, even when every field is `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetched_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelConnection {
    pub id: String,
    pub name: String,
    pub provider: String,
    pub protocol: String,
    pub base_url: String,
    /// Masked on the wire; the raw value never leaves the backend after saving.
    pub api_key: String,
    pub api_key_set: bool,
    pub models: Vec<String>,
    #[serde(default)]
    pub default_model_id: Option<String>,
    /// Optional override when the provider does not report a context window.
    #[serde(default)]
    pub context_window: Option<u64>,
    /// Provider-reported metadata keyed by model ID.
    #[serde(default)]
    pub model_metadata: BTreeMap<String, ModelMetadata>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelConnectionInput {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub provider: String,
    pub protocol: String,
    pub base_url: String,
    /// Empty means "keep the stored key" when editing.
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub models: Vec<String>,
    #[serde(default)]
    pub default_model_id: Option<String>,
    #[serde(default)]
    pub context_window: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: String,
    pub title: String,
    pub connection_id: String,
    pub model_id: String,
    #[serde(default = "default_thinking_level")]
    pub thinking_level: String,
    #[serde(default = "default_execution_mode")]
    pub execution_mode: String,
    pub pinned: bool,
    pub preview: String,
    pub mcp_ids: Vec<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub goal: Option<String>,
    #[serde(default)]
    pub worktree_path: Option<String>,
    #[serde(default)]
    pub worktree_branch: Option<String>,
    #[serde(default)]
    pub worktree_repo_root: Option<String>,
    pub message_count: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub kind: String,
}

/// A path that was dropped onto the window but cannot be attached.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RejectedFile {
    pub path: String,
    pub reason: String,
}

/// Result of turning dropped paths into attachments; `rejected` is never dropped
/// silently, so the UI can explain every file it refused.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DroppedFiles {
    pub accepted: Vec<Attachment>,
    pub rejected: Vec<RejectedFile>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolResult {
    pub kind: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<serde_json::Value>>,
    pub row_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCall {
    pub id: String,
    pub server_id: String,
    pub server_name: String,
    pub tool_name: String,
    pub args: serde_json::Value,
    pub result: Option<ToolResult>,
    pub status: String,
    pub duration_ms: Option<i64>,
    pub created_at: String,
}

/// A narrated step: an assistant message that ended before the answer
/// (`stopReason: "toolUse"`) and therefore belongs inside the activity
/// chronology, never in `ChatMessage::content`.
pub const SEGMENT_NOTE: &str = "note";
/// A closed block of the model's thinking. One block, one row: two thoughts of
/// one turn are never glued into a single wall of text.
pub const SEGMENT_THOUGHT: &str = "thought";

/// Rows stored before `kind` existed are narrated steps, so a `timeline_json`
/// written by an older build keeps rendering without a database migration.
fn default_segment_kind() -> String {
    SEGMENT_NOTE.to_string()
}

/// One segment of a turn's chronology.
///
/// `after_tools` is the number of tool calls that had started when the segment
/// closed, so the UI interleaves notes, thoughts and calls without trusting
/// timestamps.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineSegment {
    pub text: String,
    #[serde(default)]
    pub after_tools: usize,
    #[serde(default = "default_segment_kind")]
    pub kind: String,
    /// How long the model spent thinking, for a `thought` segment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
}

impl TimelineSegment {
    /// A narrated step of the turn.
    pub fn note(text: String, after_tools: usize) -> Self {
        Self {
            text,
            after_tools,
            kind: SEGMENT_NOTE.to_string(),
            duration_ms: None,
        }
    }

    /// One closed thinking block.
    pub fn thought(text: String, after_tools: usize, duration_ms: Option<u64>) -> Self {
        Self {
            text,
            after_tools,
            kind: SEGMENT_THOUGHT.to_string(),
            duration_ms,
        }
    }
}

/// One item of the live checklist the model keeps through `update_steps`.
pub const STEP_STATUSES: [&str; 5] = ["pending", "in_progress", "done", "failed", "skipped"];

/// The checklist is a UI hint, not a script: twelve entries are the ceiling.
pub const MAX_STEPS: usize = 12;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanStep {
    pub title: String,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    pub id: String,
    pub session_id: String,
    pub role: String,
    /// The final answer only. Intermediate steps live in `timeline`.
    pub content: String,
    pub thinking: Option<String>,
    pub tool_calls: Vec<ToolCall>,
    /// Chronology of the turn: intermediate text segments in order.
    #[serde(default)]
    pub timeline: Vec<TimelineSegment>,
    /// Last checklist the model wrote for this turn.
    #[serde(default)]
    pub steps: Vec<PlanStep>,
    pub attachments: Vec<Attachment>,
    pub created_at: String,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptTemplate {
    pub id: String,
    pub title: String,
    pub description: String,
    pub prompt: String,
    pub category: String,
    pub mcp_ids: Vec<String>,
    pub icon: String,
    pub builtin: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServer {
    pub id: String,
    pub name: String,
    pub short_name: String,
    pub description: String,
    pub transport: String,
    pub endpoint: String,
    /// `direct` declares the server's tools to the model; `codemode` keeps
    /// their schemas out of the prompt and exposes them to scripts only.
    #[serde(default = "default_mcp_exposure")]
    pub exposure: String,
    pub tools: Vec<String>,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub headers: serde_json::Value,
    #[serde(default)]
    pub env: serde_json::Value,
    pub enabled: bool,
    pub requires_key: bool,
    pub status: String,
    pub status_detail: Option<String>,
    pub latency_ms: Option<i64>,
    pub last_checked_at: Option<String>,
    #[serde(default)]
    pub badge: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerInput {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub transport: String,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub env: serde_json::Value,
    #[serde(default)]
    pub headers: serde_json::Value,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    /// Omitted means `direct`.
    #[serde(default)]
    pub exposure: Option<String>,
}

fn default_enabled() -> bool {
    true
}

fn default_mcp_exposure() -> String {
    "direct".into()
}

/// Native harness tool; it is not an MCP server and has no transport or ping.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltinTool {
    pub id: String,
    pub name: String,
    pub description: String,
    pub enabled: bool,
    /// UI hint such as `Experimental`; absent for stable switches.
    #[serde(default)]
    pub badge: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PiStatus {
    pub installed: bool,
    pub binary_path: Option<String>,
    pub version: Option<String>,
    pub mode: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bootstrap {
    pub sessions: Vec<Session>,
    pub templates: Vec<PromptTemplate>,
    pub mcp_servers: Vec<McpServer>,
    pub builtin_tools: Vec<BuiltinTool>,
    pub model_connections: Vec<ModelConnection>,
    pub pi: PiStatus,
    pub active_connection_id: String,
    pub active_model_id: String,
    pub btw_model_id: String,
    pub fast_model_spec: String,
    pub oracle_model_spec: String,
    pub truncate_head_lines: u32,
    pub truncate_tail_lines: u32,
    /// Whether the warm spare process is opted in (`pi_warm_spare`).
    pub warm_spare: bool,
    /// Global UI scale (`1.0` = 100 %); not part of the model-visible revision.
    pub ui_scale: f64,
    /// Global UI language (`en`, `ru`, `zh-CN`, `fr`, `de`, `es-ES`, `es-419`); not part of the model-visible revision.
    pub ui_locale: String,
    pub user_name: String,
    pub user_role: String,
    pub projects: Vec<Project>,
    pub skills: Vec<Skill>,
    /// Global rules Markdown; empty when the user has not saved any.
    pub global_rules_markdown: String,
    /// Applied learning proposals keyed by their assistant message id.
    pub applied_proposals: HashMap<String, crate::learn::ApplyReport>,
    pub db_path: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionMessages {
    pub messages: Vec<ChatMessage>,
    /// Applied learning proposals keyed by their assistant message id.
    pub applied_proposals: HashMap<String, crate::learn::ApplyReport>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateSessionInput {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub connection_id: String,
    #[serde(default)]
    pub model_id: String,
    #[serde(default)]
    pub thinking_level: String,
    #[serde(default)]
    pub execution_mode: String,
    /// `None` inherits the project defaults; `Some([])` means zero servers.
    #[serde(default)]
    pub mcp_ids: Option<Vec<String>>,
    #[serde(default)]
    pub project_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendPromptInput {
    pub session_id: String,
    pub text: String,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SendPromptResult {
    pub user_message: ChatMessage,
    pub assistant_message_id: String,
    pub session: Session,
    pub mode: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum PiEvent {
    TextDelta {
        delta: String,
    },
    ThinkingDelta {
        delta: String,
    },
    ToolCallStart {
        tool_call: ToolCall,
    },
    ToolCallResult {
        tool_call_id: String,
        result: ToolResult,
        status: String,
        duration_ms: i64,
    },
    /// An assistant message of this turn ended. `kind` is `intermediate` for a
    /// step that ran before a tool call and `final` for the answer: the reader
    /// replaces the streamed text with this authoritative, masked one.
    SegmentClosed {
        kind: String,
        text: String,
        after_tools: usize,
        /// Only a `thought` segment carries one; the others omit the field.
        #[serde(skip_serializing_if = "Option::is_none")]
        duration_ms: Option<u64>,
    },
    /// The model rewrote its checklist through `update_steps`.
    StepsUpdated {
        steps: Vec<PlanStep>,
    },
    /// Progress of a running tool. Intermediate by definition: the reader may
    /// drop it when the UI falls behind, because `tool_call_result` follows.
    ToolExecutionUpdate {
        tool_call_id: String,
        output: String,
    },
    ToolApprovalRequest {
        approval_id: String,
        title: String,
        message: String,
        /// Optional session-approval scope in `smart` mode (e.g. `"writes"`,
        /// `"bash"`, `"mcp:<server>"`). Absent in `manual` mode.
        #[serde(skip_serializing_if = "Option::is_none")]
        scope: Option<String>,
    },
    /// Transient runtime phase inside an active turn (e.g. retry backoff or
    /// auto-compaction). `None` clears the banner once normal streaming resumes.
    TurnStatus {
        #[serde(skip_serializing_if = "Option::is_none")]
        status: Option<String>,
    },
    Error {
        message: String,
    },
    UsageUpdated {
        context_tokens: u64,
        context_window: Option<u64>,
    },
    /// The process was (or will be) replaced without the chat being asked: the
    /// history survives in the pi session file, but the warm context does not.
    /// The UI must show this, never restart silently.
    ContextRestarted {
        reason: String,
    },
    Done {
        message_id: String,
        stopped: bool,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PiEventsEnvelope {
    pub session_id: String,
    pub events: Vec<PiEvent>,
}

/// Cumulative provider usage stored per harness session.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub total_tokens: u64,
    #[serde(default)]
    pub total_cost: Option<f64>,
    #[serde(default)]
    pub context_window: Option<u64>,
    #[serde(default = "default_reserve_tokens")]
    pub compaction_reserve_tokens: u64,
    #[serde(default)]
    pub last_context_tokens: Option<u64>,
    #[serde(default)]
    pub system_prompt_tokens: u64,
    #[serde(default)]
    pub skills_tokens: u64,
    #[serde(default)]
    pub tools_tokens: u64,
    #[serde(default)]
    pub turns: u64,
    #[serde(default)]
    pub tool_calls: u64,
    #[serde(default)]
    pub updated_at: String,
}

pub fn default_reserve_tokens() -> u64 {
    // pi's built-in compaction reserve; see DEFAULT_COMPACTION_SETTINGS.
    16384
}

impl Default for SessionUsage {
    fn default() -> Self {
        Self {
            input_tokens: 0,
            output_tokens: 0,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
            total_tokens: 0,
            total_cost: None,
            context_window: None,
            compaction_reserve_tokens: default_reserve_tokens(),
            last_context_tokens: None,
            system_prompt_tokens: 0,
            skills_tokens: 0,
            tools_tokens: 0,
            turns: 0,
            tool_calls: 0,
            updated_at: String::new(),
        }
    }
}

/// One provider-reported assistant usage sample.
#[derive(Debug, Clone, Default)]
pub struct UsageDelta {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub total_tokens: u64,
    pub total_cost: Option<f64>,
    pub context_tokens: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextSegment {
    pub key: String,
    pub tokens: u64,
    #[serde(default)]
    pub percent: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextItem {
    pub label: String,
    pub source: String,
    pub tokens: u64,
    pub characters: u64,
    #[serde(default)]
    pub path: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextPreviewInput {
    pub connection_id: String,
    pub model_id: String,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub mcp_ids: Vec<String>,
    #[serde(default = "default_execution_mode")]
    pub execution_mode: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextStats {
    pub session_id: String,
    pub context_window: Option<u64>,
    pub used_tokens: u64,
    pub percent: Option<f64>,
    pub compaction_reserve_tokens: u64,
    /// True when no provider usage has been recorded yet and tokens are estimated.
    pub estimated: bool,
    pub segments: Vec<ContextSegment>,
    pub top_items: Vec<ContextItem>,
    pub usage: SessionUsage,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    pub description: String,
    pub folders: Vec<String>,
    pub mcp_ids: Vec<String>,
    pub enabled_skill_ids: Vec<String>,
    pub rules_markdown: String,
    pub rules_token_budget: u32,
    pub customizations_token_budget: u32,
    pub inherit_global_rules: bool,
    pub disabled_rule_files: Vec<String>,
    pub default_connection_id: Option<String>,
    pub default_model_id: Option<String>,
    pub default_thinking_level: Option<String>,
    pub default_execution_mode: Option<String>,
    pub builtin_overrides: BTreeMap<String, bool>,
    pub sort_order: i32,
    pub chat_count: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Skill {
    pub id: String,
    pub slug: String,
    pub name: String,
    pub description: String,
    pub instructions: String,
    pub scope: String,
    pub project_id: Option<String>,
    pub token_estimate: u32,
    pub enabled: bool,
    /// Absolute path of the `SKILL.md` this skill was read from; `None` for DB-only rows.
    pub path: Option<std::path::PathBuf>,
    /// File modification time as RFC 3339 UTC, when the file can be read.
    pub modified_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateProjectInput {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub folders: Vec<String>,
    #[serde(default)]
    pub mcp_ids: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProjectInput {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub rules_markdown: Option<String>,
    #[serde(default)]
    pub rules_token_budget: Option<u32>,
    #[serde(default)]
    pub customizations_token_budget: Option<u32>,
    #[serde(default)]
    pub mcp_ids: Option<Vec<String>>,
    #[serde(default)]
    pub sort_order: Option<i32>,
    #[serde(default)]
    pub inherit_global_rules: Option<bool>,
    #[serde(default)]
    pub disabled_rule_files: Option<Vec<String>>,
    /// Absent leaves the default unchanged; `null` clears it to "same as global".
    #[serde(default, deserialize_with = "double_option")]
    pub default_connection_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub default_model_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub default_thinking_level: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub default_execution_mode: Option<Option<String>>,
    #[serde(default)]
    pub builtin_overrides: Option<BTreeMap<String, bool>>,
}

/// Distinguishes an absent field (`None`) from an explicit JSON `null`
/// (`Some(None)`) for fields that can be cleared back to the global default.
fn double_option<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateSkillInput {
    pub scope: String,
    #[serde(default)]
    pub project_id: Option<String>,
    pub slug: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub instructions: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSkillInput {
    pub skill_id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub instructions: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BreakdownItem {
    pub label: String,
    pub source: String,
    pub tokens: u32,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub demoted: bool,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BudgetBar {
    pub used: u32,
    pub budget: u32,
    pub percent: f64,
    pub items: Vec<BreakdownItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectContextBreakdown {
    pub project_id: String,
    pub folders: Vec<String>,
    pub rules: BudgetBar,
    pub skills: BudgetBar,
    pub mcp_tools: BudgetBar,
    pub other: BudgetBar,
    pub discovered_files: Vec<String>,
    #[serde(default)]
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditEvent {
    pub id: String,
    pub session_id: Option<String>,
    pub project_id: Option<String>,
    pub kind: String,
    pub payload: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub message_id: String,
    pub session_id: String,
    pub session_title: String,
    pub project_id: Option<String>,
    pub role: String,
    pub snippet: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProxyConfig {
    pub http_proxy: String,
    pub https_proxy: String,
    pub no_proxy: String,
    pub ca_bundle_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecurityStatus {
    pub encryption_backend: String,
    pub os_confinement: String,
    pub secrets_encrypted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelUsageRow {
    pub model_id: String,
    pub total_tokens: i64,
    pub total_cost: f64,
    pub session_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectUsageRow {
    pub project_id: Option<String>,
    pub project_name: String,
    pub total_tokens: i64,
    pub total_cost: f64,
    pub session_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageAnalytics {
    pub total_tokens: i64,
    pub total_cost: f64,
    pub monthly_budget_usd: Option<f64>,
    pub by_model: Vec<ModelUsageRow>,
    pub by_project: Vec<ProjectUsageRow>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlashCommand {
    pub name: String,
    pub description: String,
    pub source: String,
    pub kind: String,
    #[serde(default)]
    pub argument_hint: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
}

/// A slash prompt managed on disk. `name` is the slug (the `.md` file stem).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptRecord {
    pub id: String,
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub argument_hint: Option<String>,
    pub body: String,
    pub scope: String,
    #[serde(default)]
    pub project_id: Option<String>,
    pub path: std::path::PathBuf,
    #[serde(default)]
    pub modified_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatePromptInput {
    pub scope: String,
    #[serde(default)]
    pub project_id: Option<String>,
    pub slug: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub argument_hint: Option<String>,
    #[serde(default)]
    pub body: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePromptInput {
    pub prompt_id: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub argument_hint: Option<String>,
    #[serde(default)]
    pub body: String,
}

/// `/btw` answers stay outside the main dialogue history,
/// so they never leak into the next step context.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SideQuestion {
    pub id: String,
    pub session_id: String,
    pub question: String,
    pub answer: String,
    pub model_id: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoffResult {
    pub session: Session,
    pub brief: String,
}

/// One reversible DLP placeholder mapping stored locally per session.
/// Never sent to the model: cloud receives `token`, UI restores `original`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultEntry {
    pub session_id: String,
    pub token: String,
    pub original: String,
    pub category: String,
    pub source: String,
    pub created_at: String,
}

/// Engine family used by a Smart DLP model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DlpModelKind {
    GlinerSpan,
    TokenClassification,
    PresidioHttp,
}

/// Where a Smart DLP model came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DlpModelSource {
    Preset,
    Local,
    Http,
}

/// Summary of one available, installed, or custom BYOM DLP model.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DlpModelInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub kind: DlpModelKind,
    pub source: DlpModelSource,
    pub installed: bool,
    pub active: bool,
    pub disk_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approx_size_mb: Option<u32>,
    pub languages: Vec<String>,
    pub threshold: f32,
    pub labels: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint_url: Option<String>,
    pub is_network: bool,
}

/// Availability and catalog state of the Smart DLP engine (presets + BYOM).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartDlpStatus {
    pub installed: bool,
    pub loaded: bool,
    pub model_name: String,
    pub active_model_id: String,
    pub disk_bytes: u64,
    pub supported_platform: bool,
    pub models: Vec<DlpModelInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// One detected span returned by a dry-run DLP model test.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DlpTestSpan {
    pub start: usize,
    pub end: usize,
    pub text: String,
    pub category: String,
}

/// Dry-run output from `test_smart_dlp_model`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DlpTestResult {
    pub model_id: String,
    pub masked_text: String,
    pub spans: Vec<DlpTestSpan>,
    pub elapsed_ms: u64,
}

/// Payload for importing a local HF/Optimum ONNX model folder (BYOM).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportLocalDlpRequest {
    pub source_dir: String,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub kind: Option<DlpModelKind>,
    #[serde(default)]
    pub threshold: Option<f32>,
    #[serde(default)]
    pub labels: Option<BTreeMap<String, String>>,
}

/// Payload for registering a corporate Presidio-compatible HTTP `/analyze` endpoint.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavePresidioEndpointRequest {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub endpoint_url: String,
    #[serde(default)]
    pub auth_header: Option<String>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub threshold: Option<f32>,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
    #[serde(default)]
    pub labels: Option<BTreeMap<String, String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledJob {
    pub id: String,
    pub name: String,
    pub project_id: Option<String>,
    pub command: String,
    pub cwd: Option<String>,
    pub interval_minutes: i64,
    pub enabled: bool,
    pub last_run_at: Option<String>,
    pub last_status: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpsertScheduledJobInput {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub project_id: Option<String>,
    pub command: String,
    #[serde(default)]
    pub cwd: Option<String>,
    pub interval_minutes: i64,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_string_and_object_model_ids() {
        assert_eq!(
            parse_model_ids(r#"["alpha","beta"]"#),
            vec!["alpha".to_string(), "beta".to_string()]
        );
        assert_eq!(
            parse_model_ids(r#"[{"id":"alpha","reasoning":true},{"id":"beta"}]"#),
            vec!["alpha".to_string(), "beta".to_string()]
        );
    }

    #[test]
    fn update_project_input_distinguishes_absent_null_and_value() {
        let absent: UpdateProjectInput =
            serde_json::from_str(r#"{"name":"x"}"#).expect("absent fields");
        assert_eq!(absent.default_connection_id, None);
        assert_eq!(absent.default_model_id, None);
        assert_eq!(absent.default_thinking_level, None);
        assert_eq!(absent.default_execution_mode, None);

        let cleared: UpdateProjectInput = serde_json::from_str(
            r#"{
                "defaultConnectionId": null,
                "defaultModelId": null,
                "defaultThinkingLevel": null,
                "defaultExecutionMode": null
            }"#,
        )
        .expect("explicit null clears");
        assert_eq!(cleared.default_connection_id, Some(None));
        assert_eq!(cleared.default_model_id, Some(None));
        assert_eq!(cleared.default_thinking_level, Some(None));
        assert_eq!(cleared.default_execution_mode, Some(None));

        let set: UpdateProjectInput = serde_json::from_str(
            r#"{
                "defaultConnectionId": "conn-1",
                "defaultModelId": "model-1",
                "defaultThinkingLevel": "high",
                "defaultExecutionMode": "auto"
            }"#,
        )
        .expect("explicit values set");
        assert_eq!(set.default_connection_id, Some(Some("conn-1".into())));
        assert_eq!(set.default_model_id, Some(Some("model-1".into())));
        assert_eq!(set.default_thinking_level, Some(Some("high".into())));
        assert_eq!(set.default_execution_mode, Some(Some("auto".into())));
    }

    #[test]
    fn update_project_input_reads_profile_flags_and_overrides() {
        let input: UpdateProjectInput = serde_json::from_str(
            r#"{
                "inheritGlobalRules": false,
                "disabledRuleFiles": ["C:/repo/.g-harness/rules/a.md"],
                "builtinOverrides": {"search_sessions": false, "analyze_file": true}
            }"#,
        )
        .expect("profile fields");
        assert_eq!(input.inherit_global_rules, Some(false));
        assert_eq!(
            input.disabled_rule_files,
            Some(vec!["C:/repo/.g-harness/rules/a.md".to_string()])
        );
        let overrides = input.builtin_overrides.expect("overrides");
        assert_eq!(overrides.get("search_sessions"), Some(&false));
        assert_eq!(overrides.get("analyze_file"), Some(&true));
    }

    #[test]
    fn create_session_input_defaults_empty_resolvable_fields() {
        let input: CreateSessionInput =
            serde_json::from_str(r#"{"mcpIds":[]}"#).expect("optional selections");
        assert!(input.connection_id.is_empty());
        assert!(input.model_id.is_empty());
        assert!(input.thinking_level.is_empty());
        assert!(input.execution_mode.is_empty());
    }

    #[test]
    fn create_session_input_distinguishes_absent_and_empty_mcp_selection() {
        let absent: CreateSessionInput = serde_json::from_str("{}").expect("absent selection");
        assert_eq!(
            absent.mcp_ids, None,
            "an omitted mcpIds must mean the project defaults"
        );

        let empty: CreateSessionInput =
            serde_json::from_str(r#"{"mcpIds":[]}"#).expect("explicit empty selection");
        assert_eq!(
            empty.mcp_ids,
            Some(Vec::new()),
            "an explicit empty array must mean zero MCP servers"
        );
    }
}

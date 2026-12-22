import type { Locale } from "./i18n/core";

export type ApiProtocol =
  | "openai-completions"
  | "openai-responses"
  | "anthropic-messages"
  | "google-generative-ai"
  | "pi-native"
  | "pi-oauth";

export type ModelProvider =
  | "custom"
  | "openai"
  | "anthropic"
  | "google"
  | "ollama"
  | "ollama-cloud"
  | "openrouter"
  | "deepseek"
  | "mistral"
  | "groq"
  | "xai"
  | "zai"
  | "kimi-coding"
  | "openai-codex"
  | "github-copilot"
  | "qwen-token-plan-individual";

/** Native levels accepted by `pi --thinking`. */
export type ThinkingLevel = "off" | "minimal" | "low" | "medium" | "high" | "xhigh";

export const THINKING_LEVELS: ThinkingLevel[] = [
  "off",
  "minimal",
  "low",
  "medium",
  "high",
  "xhigh",
];

/** Supported UI scale range and step; mirrors the constants in `db.rs`. */
export const UI_SCALE_MIN = 0.85;
export const UI_SCALE_MAX = 1.35;
export const UI_SCALE_STEP = 0.05;

/** A scale the backend can persist: inside the range and exactly on a 0.05 step. */
export function isUiScale(scale: number): boolean {
  if (!Number.isFinite(scale) || scale < UI_SCALE_MIN || scale > UI_SCALE_MAX) {
    return false;
  }
  const steps = scale / UI_SCALE_STEP;
  return Math.abs(steps - Math.round(steps)) < 1e-9;
}

/** Moves one step and clamps to the supported range. */
export function stepUiScale(scale: number, delta: number): number {
  const next = Math.round((scale + delta) * 100) / 100;
  return Math.min(UI_SCALE_MAX, Math.max(UI_SCALE_MIN, next));
}

export type ModelMetadata = {
  contextWindow?: number | null;
  maxTokens?: number | null;
  reasoning?: boolean | null;
  vision?: boolean | null;
  source?: string | null;
  fetchedAt?: string | null;
};

export type RemoteModel = {
  id: string;
  metadata: ModelMetadata;
};

export type OAuthEvent = {
  provider: string;
  kind: "status" | "output" | "url" | "device_code" | "done";
  text?: string | null;
  url?: string | null;
  userCode?: string | null;
  done: boolean;
  success: boolean;
  message?: string | null;
};

export type OAuthStatus = {
  status: "ready" | "not_ready" | "invalid" | string;
  provider: string;
  authType?: string | null;
  reason?: string | null;
};

export type PiCatalogModel = {
  provider: string;
  id: string;
  contextWindow?: number | null;
  maxTokens?: number | null;
  reasoning: boolean;
  vision: boolean;
};

export type ModelConnection = {
  id: string;
  name: string;
  provider: ModelProvider | string;
  protocol: ApiProtocol | string;
  baseUrl: string;
  apiKey: string;
  apiKeySet: boolean;
  models: string[];
  defaultModelId?: string | null;
  contextWindow?: number | null;
  modelMetadata: Record<string, ModelMetadata>;
  createdAt: string;
  updatedAt: string;
};

export type ModelConnectionInput = {
  id?: string | null;
  name: string;
  provider: ModelProvider | string;
  protocol: ApiProtocol;
  baseUrl: string;
  apiKey?: string | null;
  models: string[];
  defaultModelId?: string | null;
  contextWindow?: number | null;
};

export type Session = {
  id: string;
  title: string;
  connectionId: string;
  modelId: string;
  thinkingLevel: ThinkingLevel | string;
  executionMode: "readonly" | "manual" | "smart" | "auto" | string;
  pinned: boolean;
  preview: string;
  mcpIds: string[];
  projectId: string | null;
  goal?: string | null;
  worktreePath?: string | null;
  worktreeBranch?: string | null;
  worktreeRepoRoot?: string | null;
  messageCount: number;
  createdAt: string;
  updatedAt: string;
};

export type Attachment = {
  name: string;
  path: string;
  size: number;
  kind: string;
};

/** A dropped path the backend refused, with the reason it gave. */
export type RejectedFile = {
  path: string;
  reason: string;
};

/** Result of describing dropped paths: accepted attachments plus refusals. */
export type DroppedFiles = {
  accepted: Attachment[];
  rejected: RejectedFile[];
};

export type ToolResult = {
  kind: "table" | "json" | "text" | string;
  columns: string[];
  rows: unknown[][];
  rowCount: number;
  text?: string | null;
};

export type ToolCall = {
  id: string;
  serverId: string;
  serverName: string;
  toolName: string;
  args: Record<string, unknown>;
  result?: ToolResult | null;
  status: "running" | "success" | "error" | string;
  durationMs?: number | null;
  createdAt: string;
};

/**
 * `note` is a narrated step of the turn, `thought` one closed block of the
 * model's thinking. Rust writes both.
 */
export type TimelineSegmentKind = "note" | "thought";

/** One segment of a turn's chronology, with the tool count it followed. */
export type TimelineSegment = {
  text: string;
  afterTools: number;
  kind: TimelineSegmentKind;
  /** How long the model spent thinking; only a `thought` has one. */
  durationMs?: number;
};

export const STEP_STATUSES = ["pending", "in_progress", "done", "failed", "skipped"] as const;
export type StepStatus = (typeof STEP_STATUSES)[number];

/** One item of the live checklist the model writes through `update_steps`. */
export type PlanStep = {
  title: string;
  status: StepStatus | string;
};

export type ChatMessage = {
  id: string;
  sessionId: string;
  role: "user" | "assistant";
  /** The final answer only; intermediate steps live in `timeline`. */
  content: string;
  error?: string | null;
  thinking?: string | null;
  toolCalls: ToolCall[];
  /** Chronology of the turn: intermediate text segments in order. */
  timeline: TimelineSegment[];
  /** Last checklist the model wrote for this turn. */
  steps: PlanStep[];
  attachments: Attachment[];
  createdAt: string;
  status: "streaming" | "done" | "error" | "stopped" | string;
};

export type PromptTemplate = {
  id: string;
  title: string;
  description: string;
  prompt: string;
  category: string;
  mcpIds: string[];
  icon: string;
  builtin: boolean;
};

export type McpServer = {
  id: string;
  name: string;
  shortName: string;
  description: string;
  transport: "stdio" | "http" | string;
  endpoint: string;
  /** How pi exposes the server's tools: directly or only inside codemode scripts. */
  exposure: "direct" | "codemode";
  tools: string[];
  command?: string | null;
  args: string[];
  headers?: Record<string, string> | null;
  env?: Record<string, string> | null;
  enabled: boolean;
  requiresKey: boolean;
  status: "unknown" | "online" | "offline" | "checking" | string;
  statusDetail?: string | null;
  latencyMs?: number | null;
  lastCheckedAt?: string | null;
  badge?: string | null;
  category?: string | null;
};

export type McpServerInput = {
  id?: string | null;
  name: string;
  transport: "stdio" | "http";
  command?: string | null;
  args: string[];
  url?: string | null;
  env: Record<string, string>;
  headers: Record<string, string>;
  enabled: boolean;
  /** Defaults to "direct" when omitted. */
  exposure?: "direct" | "codemode";
};

export type BuiltinTool = {
  id: string;
  name: string;
  description: string;
  enabled: boolean;
  /** "Experimental" for the codemode switch. */
  badge?: string | null;
};

export type PiStatus = {
  installed: boolean;
  binaryPath?: string | null;
  version?: string | null;
  mode: "rpc" | "blocked" | string;
  detail: string;
};

export type Project = {
  id: string;
  name: string;
  description: string;
  folders: string[];
  mcpIds: string[];
  enabledSkillIds: string[];
  rulesMarkdown: string;
  rulesTokenBudget: number;
  customizationsTokenBudget: number;
  /** Whether project chats also receive the global rules markdown. */
  inheritGlobalRules: boolean;
  /** Absolute rule-file paths excluded from `.g-harness/rules`. */
  disabledRuleFiles: string[];
  /** `null` means "same as global". */
  defaultConnectionId: string | null;
  /** `null` means "same as global". */
  defaultModelId: string | null;
  /** `null` means "same as global". */
  defaultThinkingLevel: string | null;
  /** `null` means "same as global". */
  defaultExecutionMode: string | null;
  /** Known built-in tool names applied after the global policy. */
  builtinOverrides: Record<string, boolean>;
  sortOrder: number;
  chatCount: number;
  createdAt: string;
  updatedAt: string;
};

/** Which categories of sensitive text the harness masks before it reaches pi. */
export type MaskingPolicy = {
  secrets: boolean;
  email: boolean;
  phone: boolean;
  personalId: boolean;
  reversible: boolean;
  smartEntities: boolean;
  enabledPacks: string[];
};

export const defaultMaskingPolicy: MaskingPolicy = {
  secrets: true,
  email: true,
  phone: true,
  personalId: false,
  reversible: false,
  smartEntities: false,
  enabledPacks: ["universal-financial"],
};

/** Metadata summary for a built-in, global corporate, or project DLP rule pack. */
export type DlpPackInfo = {
  id: string;
  name: string;
  description: string;
  region: string;
  scope: "builtin" | "global" | "project" | string;
  enabled: boolean;
  rulesCount: number;
  termsCount: number;
  stopWordsCount: number;
  editable: boolean;
};

/** One reversible local DLP placeholder mapping for a session. */
export type VaultEntry = {
  sessionId: string;
  token: string;
  original: string;
  category: string;
  source: "regex" | "ner" | "manual" | string;
  createdAt: string;
};

export type DlpModelKind = "gliner-span" | "token-classification" | "presidio-http";

export type DlpModelSource = "preset" | "local" | "http";

export type DlpModelInfo = {
  id: string;
  name: string;
  description: string;
  kind: DlpModelKind;
  source: DlpModelSource;
  installed: boolean;
  active: boolean;
  diskBytes: number;
  approxSizeMb?: number | null;
  languages: string[];
  threshold: number;
  labels: Record<string, string>;
  endpointUrl?: string | null;
  isNetwork: boolean;
};

/** Availability and catalog state of the Smart DLP engine (presets + BYOM). */
export type SmartDlpStatus = {
  installed: boolean;
  loaded: boolean;
  modelName: string;
  activeModelId: string;
  diskBytes: number;
  supportedPlatform: boolean;
  models: DlpModelInfo[];
  error?: string | null;
};

export type DlpTestSpan = {
  start: number;
  end: number;
  text: string;
  category: string;
};

export type DlpTestResult = {
  modelId: string;
  maskedText: string;
  spans: DlpTestSpan[];
  elapsedMs: number;
};

export type ImportLocalDlpRequest = {
  sourceDir: string;
  id?: string | null;
  name?: string | null;
  kind?: DlpModelKind | null;
  threshold?: number | null;
  labels?: Record<string, string> | null;
};

export type SavePresidioEndpointRequest = {
  id?: string | null;
  name: string;
  endpointUrl: string;
  authHeader?: string | null;
  language?: string | null;
  threshold?: number | null;
  timeoutMs?: number | null;
  labels?: Record<string, string> | null;
};

export type DlpDownloadProgress = {
  stage: "runtime" | "tokenizer" | "model" | "weights" | "done" | string;
  percent: number;
};

export type Skill = {
  id: string;
  /** File slug used for the on-disk `SKILL.md` and `/skill:<slug>`. */
  slug: string;
  name: string;
  description: string;
  instructions: string;
  scope: "global" | "project" | "repo" | string;
  projectId?: string | null;
  tokenEstimate: number;
  enabled: boolean;
  /** Absolute path of the `SKILL.md` this skill was read from, when it lives on disk. */
  path?: string | null;
  /** File modification time as RFC 3339 UTC, when the file can be read. */
  modifiedAt?: string | null;
};

export type BreakdownItem = {
  label: string;
  source: string;
  tokens: number;
  path?: string | null;
  demoted: boolean;
  note?: string | null;
};

export type BudgetBar = {
  used: number;
  budget: number;
  percent: number;
  items: BreakdownItem[];
};

export type ProjectContextBreakdown = {
  projectId: string;
  folders: string[];
  rules: BudgetBar;
  skills: BudgetBar;
  mcpTools: BudgetBar;
  other: BudgetBar;
  discoveredFiles: string[];
  warning?: string | null;
};

export type AuditEvent = {
  id: string;
  sessionId?: string | null;
  projectId?: string | null;
  kind: string;
  payload: string;
  createdAt: string;
};

export type SearchHit = {
  messageId: string;
  sessionId: string;
  sessionTitle: string;
  projectId?: string | null;
  role: string;
  snippet: string;
  createdAt: string;
};

export type ProxyConfig = {
  httpProxy: string;
  httpsProxy: string;
  noProxy: string;
  caBundlePath: string;
};

export type SecurityStatus = {
  encryptionBackend: string;
  osConfinement: string;
  secretsEncrypted: boolean;
};

export type FileChange = {
  path: string;
  existedBefore: boolean;
  beforeContent?: string | null;
  afterContent?: string | null;
  diff: string;
};

export type TurnCheckpoint = {
  id: string;
  sessionId: string;
  messageId: string;
  createdAt: string;
  files: FileChange[];
};

export type ModelUsageRow = {
  modelId: string;
  totalTokens: number;
  totalCost: number;
  sessionCount: number;
};

export type ProjectUsageRow = {
  projectId?: string | null;
  projectName: string;
  totalTokens: number;
  totalCost: number;
  sessionCount: number;
};

export type UsageAnalytics = {
  totalTokens: number;
  totalCost: number;
  monthlyBudgetUsd?: number | null;
  byModel: ModelUsageRow[];
  byProject: ProjectUsageRow[];
};

export type SettingsSectionId =
  | "connections"
  | "behavior"
  | "builtin"
  | "mcp"
  | "skills"
  | "prompts"
  | "rules"
  | "masking"
  | "automations"
  | "audit"
  | "network"
  | "appearance"
  | "runtime";

export type SlashCommandSource = "Builtin" | "Global" | "Project";

export type SlashCommand = {
  name: string;
  description: string;
  source: SlashCommandSource | string;
  kind: "builtin" | "prompt" | "skill" | string;
  argumentHint?: string | null;
  path?: string | null;
};

/** `/btw` side answer: stored separately from the main dialogue history. */
export type SideQuestion = {
  id: string;
  sessionId: string;
  question: string;
  answer: string;
  modelId: string;
  createdAt: string;
};

export type BgTaskStatus = "running" | "done" | "error";

export type BackgroundTask = {
  id: string;
  sessionId: string;
  title: string;
  command: string;
  status: BgTaskStatus;
  output: string;
  startedAt: number;
  durationMs?: number | null;
  exitCode?: number | null;
  pid?: number | null;
};

export type BgTaskEvent =
  | { type: "started"; sessionId: string; task: BackgroundTask }
  | { type: "output"; sessionId: string; taskId: string; chunk: string }
  | {
      type: "exited";
      sessionId: string;
      taskId: string;
      status: BgTaskStatus;
      durationMs: number;
      exitCode?: number | null;
    };

export type Bootstrap = {
  sessions: Session[];
  templates: PromptTemplate[];
  mcpServers: McpServer[];
  builtinTools: BuiltinTool[];
  modelConnections: ModelConnection[];
  pi: PiStatus;
  activeConnectionId: string;
  activeModelId: string;
  btwModelId: string;
  fastModelSpec: string;
  oracleModelSpec: string;
  truncateHeadLines: number;
  truncateTailLines: number;
  warmSpare: boolean;
  userName: string;
  userRole: string;
  /** Global UI scale (`1` = 100 %). */
  uiScale: number;
  /** Global UI language (`en`, `ru`, `zh-CN`, `fr`, `de`, `es-ES`, `es-419`). */
  uiLocale: Locale;
  projects: Project[];
  skills: Skill[];
  /** Global rules Markdown; empty when the user has not saved any. */
  globalRulesMarkdown: string;
  /** Applied learning proposals keyed by their assistant message id. */
  appliedProposals: Record<string, LearningApplyReport>;
  dbPath: string;
};

export type SessionMessages = {
  messages: ChatMessage[];
  /** Applied learning proposals keyed by their assistant message id. */
  appliedProposals: Record<string, LearningApplyReport>;
};

export type CreateSessionInput = {
  title?: string | null;
  connectionId: string;
  modelId: string;
  thinkingLevel: ThinkingLevel;
  executionMode: "readonly" | "manual" | "smart" | "auto";
  /** `[]` explicitly starts with no MCP servers; `null`/absent uses project defaults. */
  mcpIds?: string[] | null;
  projectId?: string | null;
};

export type SendPromptResult = {
  userMessage: ChatMessage;
  assistantMessageId: string;
  session: Session;
  mode: string;
};

export type PreviewPayload = {
  sessionId: string;
  kind: "file" | "url" | "html";
  url?: string;
  html?: string;
  title: string;
  filePath?: string | null;
};

export type PiEvent =
  | { type: "text_delta"; delta: string }
  | { type: "thinking_delta"; delta: string }
  | { type: "tool_call_start"; toolCall: ToolCall }
  | {
      type: "tool_call_result";
      toolCallId: string;
      result: ToolResult;
      status: string;
      durationMs: number;
    }
  /**
   * One assistant message, or one thinking block, of the turn ended.
   * `intermediate` moves the streamed text into the activity timeline, `final`
   * makes it the answer, `thought` closes a thinking block on its own row.
   */
  | {
      type: "segment_closed";
      kind: "intermediate" | "final" | "thought";
      text: string;
      afterTools: number;
      durationMs?: number;
    }
  /** The model rewrote its checklist through `update_steps`. */
  | { type: "steps_updated"; steps: PlanStep[] }
  | {
      type: "tool_approval_request";
      approvalId: string;
      title: string;
      message: string;
      scope?: string | null;
    }
  | { type: "turn_status"; status?: string | null }
  | { type: "tool_execution_update"; toolCallId: string; output: string }
  | { type: "error"; message: string }
  | { type: "usage_updated"; contextTokens: number; contextWindow?: number | null }
  | { type: "context_restarted"; reason: string }
  | { type: "done"; messageId: string; stopped: boolean };

/** One batch off `pi://events`: the events belong to one session, in order. */
export type PiEventsEnvelope = {
  sessionId: string;
  events: PiEvent[];
};

export type SessionUsage = {
  inputTokens: number;
  outputTokens: number;
  cacheReadTokens: number;
  cacheWriteTokens: number;
  totalTokens: number;
  totalCost?: number | null;
  contextWindow?: number | null;
  compactionReserveTokens: number;
  lastContextTokens?: number | null;
  systemPromptTokens: number;
  skillsTokens: number;
  toolsTokens: number;
  turns: number;
  toolCalls: number;
  updatedAt: string;
};

export type ContextSegment = {
  key: "messages" | "tools" | "system" | "skills" | "compaction" | "free" | string;
  tokens: number;
  percent?: number | null;
};

export type ContextItem = {
  label: string;
  source: "message" | "tool" | string;
  tokens: number;
  characters: number;
  path?: string | null;
};

export type ContextPreviewInput = {
  connectionId: string;
  modelId: string;
  projectId?: string | null;
  mcpIds: string[];
  executionMode: "readonly" | "manual" | "smart" | "auto" | string;
};

export type ContextStats = {
  sessionId: string;
  contextWindow?: number | null;
  usedTokens: number;
  percent?: number | null;
  compactionReserveTokens: number;
  estimated: boolean;
  segments: ContextSegment[];
  topItems: ContextItem[];
  usage: SessionUsage;
};

export type CreateProjectInput = {
  name: string;
  description?: string;
  folders?: string[];
  mcpIds?: string[];
};

export type UpdateProjectInput = {
  name?: string;
  description?: string;
  rulesMarkdown?: string;
  rulesTokenBudget?: number;
  customizationsTokenBudget?: number;
  mcpIds?: string[];
  sortOrder?: number;
  inheritGlobalRules?: boolean;
  disabledRuleFiles?: string[];
  /** Omit to keep the current default; `null` clears it to "same as global". */
  defaultConnectionId?: string | null;
  /** Omit to keep the current default; `null` clears it to "same as global". */
  defaultModelId?: string | null;
  /** Omit to keep the current default; `null` clears it to "same as global". */
  defaultThinkingLevel?: string | null;
  /** Omit to keep the current default; `null` clears it to "same as global". */
  defaultExecutionMode?: string | null;
  builtinOverrides?: Record<string, boolean>;
};

/** Scope of an owned skill: the global store or one project's store. */
export type SkillScopeInput =
  | { scope: "global"; projectId?: null }
  | { scope: "project"; projectId: string };

export type CreateSkillInput = SkillScopeInput & {
  slug: string;
  name: string;
  description?: string;
  instructions?: string;
};

export type UpdateSkillInput = {
  skillId: string;
  name: string;
  description?: string;
  instructions?: string;
};

export type LearningProposalItem = {
  kind:
    | "global_rule"
    | "project_rule"
    | "global_skill"
    | "project_skill"
    | "global_prompt"
    | "project_prompt";
  operation: "create" | "update" | "append";
  slug?: string | null;
  name?: string | null;
  description?: string | null;
  argumentHint?: string | null;
  content: string;
  rationale: string;
  validation: string;
};

export type LearningProposal = {
  version: number;
  summary: string;
  items: LearningProposalItem[];
};

export type LearningApplyItem = {
  kind: string;
  operation: string;
  scope: string;
  slug?: string | null;
  name?: string | null;
  status: string;
  detail: string;
};

export type LearningApplyReport = {
  summary: string;
  applied: number;
  items: LearningApplyItem[];
};

/** A slash prompt managed on disk. `name` is the slug (the `.md` file stem). */
export type PromptRecord = {
  id: string;
  name: string;
  description: string;
  argumentHint?: string | null;
  body: string;
  scope: "global" | "project" | "repo" | string;
  projectId?: string | null;
  path: string;
  modifiedAt?: string | null;
};

export type CreatePromptInput = {
  scope: "global" | "project" | string;
  projectId?: string | null;
  slug: string;
  description?: string;
  argumentHint?: string | null;
  body?: string;
};

export type UpdatePromptInput = {
  promptId: string;
  description?: string;
  argumentHint?: string | null;
  body?: string;
};

export type ScheduledJob = {
  id: string;
  name: string;
  projectId?: string | null;
  command: string;
  cwd?: string | null;
  intervalMinutes: number;
  enabled: boolean;
  lastRunAt?: string | null;
  lastStatus?: string | null;
  createdAt: string;
};

export type UpsertScheduledJobInput = {
  id?: string | null;
  name: string;
  projectId?: string | null;
  command: string;
  cwd?: string | null;
  intervalMinutes: number;
  enabled?: boolean;
};

export type AppUpdateInfo = {
  currentVersion: string;
  available: boolean;
  version?: string | null;
  notes?: string | null;
  pubDate?: string | null;
};

export type AppUpdateProgress = {
  stage: "downloading" | "installing" | "ready";
  version: string;
  downloaded: number;
  total?: number | null;
  percent?: number | null;
};

export type BundleExportSummary = {
  path: string;
  skillsCount: number;
  promptsCount: number;
  mcpCount: number;
  glossaryCount: number;
};

export type BundleImportSummary = {
  skillsImported: number;
  promptsImported: number;
  mcpTemplatesAdded: number;
  glossaryWritten: boolean;
};

export type HandoffResult = {
  session: Session;
  brief: string;
};

export type WorktreeStatus = {
  path: string;
  branch: string;
  baseBranch: string;
  dirtyFiles: string[];
  aheadCommits: number;
  diffStat: string;
};

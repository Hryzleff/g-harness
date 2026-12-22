import { create } from "zustand";
import { toast } from "sonner";
import * as api from "./api";
import { isLocale, type Locale, pluralKey, setLocale, t } from "./i18n";
import { composeWithQuotes } from "./selection-quote";
import type {
  Attachment,
  BuiltinTool,
  ChatMessage,
  ContextStats,
  CreatePromptInput,
  LearningApplyReport,
  McpServer,
  McpServerInput,
  MaskingPolicy,
  ModelConnection,
  ModelConnectionInput,
  PiCatalogModel,
  PiEvent,
  PiEventsEnvelope,
  PiStatus,
  PreviewPayload,
  Project,
  ProjectContextBreakdown,
  PromptRecord,
  PromptTemplate,
  Session,
  SettingsSectionId,
  SideQuestion,
  Skill,
  SlashCommand,
  SmartDlpStatus,
  ThinkingLevel,
  ToolCall,
  TurnCheckpoint,
  UpdateProjectInput,
  UpdatePromptInput,
  UpdateSkillInput,
  VaultEntry,
} from "./types";
import { defaultMaskingPolicy } from "./types";
import {
  applyPiEvent,
  approvalFor,
  emptyRun,
  runBusy,
  statusOf,
  type Approval,
  type Runs,
  type SessionStatus,
} from "./session-runs";
import { isUiScale } from "./types";
import { isTaskTool } from "./activity";
import {
  appendTaskOutput,
  resultTextOf,
  sessionTaskFromBackground,
  settleTask,
  taskOf,
  type SessionTask,
} from "./tasks";
import type { BgTaskEvent } from "./types";
import { composerDefaultsForProject } from "./project-defaults";
import {
  SIDEBAR_DEFAULT_WIDTH,
  SIDEBAR_WIDTH_KEY,
  TASK_DRAWER_DEFAULT_WIDTH,
  TASK_DRAWER_WIDTH_KEY,
  clampSidebarWidth,
  clampTaskDrawerWidth,
  readStoredWidth,
  storeWidth,
  type WidthStorage,
} from "./panel-widths";

type Panel = "mcp" | "templates" | "settings" | null;
type Theme = "dark" | "light";

const THEME_KEY = "g-harness-theme";
const SHOW_THINKING_KEY = "g-harness-show-activity-thinking";

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function initialTheme(): Theme {
  if (typeof window === "undefined") return "dark";
  return window.localStorage.getItem(THEME_KEY) === "light" ? "light" : "dark";
}

/** Whether the activity block renders the model's thinking. Display only: the
 * `--thinking` level the model runs with is untouched. */
function initialShowThinking(): boolean {
  if (typeof window === "undefined") return true;
  return window.localStorage.getItem(SHOW_THINKING_KEY) !== "false";
}

function applyTheme(theme: Theme) {
  if (typeof document === "undefined") return;
  document.documentElement.classList.toggle("dark", theme === "dark");
  document.documentElement.style.colorScheme = theme;
  window.localStorage.setItem(THEME_KEY, theme);
}

/** `localStorage` for the panel widths, or `null` where there is no window. */
function widthStorage(): WidthStorage | null {
  return typeof window === "undefined" ? null : window.localStorage;
}

/** The width the user dragged to; the rendered width is clamped per viewport. */
function initialSidebarWidth(): number {
  return readStoredWidth(widthStorage(), SIDEBAR_WIDTH_KEY, SIDEBAR_DEFAULT_WIDTH);
}

function initialTaskDrawerWidth(): number {
  return readStoredWidth(widthStorage(), TASK_DRAWER_WIDTH_KEY, TASK_DRAWER_DEFAULT_WIDTH);
}

function initialViewportWidth(): number {
  return typeof window === "undefined" ? 1_280 : window.innerWidth;
}

/**
 * A run that waits for an approval is still occupied by the agent turn, and a
 * mid-turn `error` is only an annotation: liveness is `active`, not the status.
 */
function patchStreaming(
  messages: ChatMessage[],
  messageId: string | null,
  patch: (message: ChatMessage) => ChatMessage,
) {
  if (!messageId) return messages;
  const index = messages.findIndex(
    (message) => message.id === messageId && message.role === "assistant",
  );
  if (index === -1) return messages;
  const next = [...messages];
  next[index] = patch(next[index]);
  return next;
}

/**
 * The transcript the store already holds for a session. A chat that was never
 * opened has none yet, so the visible array stands in for the active one.
 */
function transcriptOf(state: AppStore, sessionId: string): ChatMessage[] {
  const cached = state.messagesBySession[sessionId];
  if (cached) return cached;
  return state.activeSessionId === sessionId ? state.messages : [];
}

/**
 * Stores one session's transcript. Only the chat on screen is mirrored into
 * `messages`: a background write must never touch the visible array.
 */
function withTranscript(
  state: AppStore,
  sessionId: string,
  messages: ChatMessage[],
): Partial<AppStore> {
  const messagesBySession = { ...state.messagesBySession, [sessionId]: messages };
  return state.activeSessionId === sessionId
    ? { messagesBySession, messages }
    : { messagesBySession };
}

/**
 * Patches one message of one session's transcript, background included.
 * Returns null when there is nothing to patch, so no empty transcript is born
 * for a session the user never opened.
 */
function patchTranscript(
  state: AppStore,
  sessionId: string,
  messageId: string | null,
  patch: (message: ChatMessage) => ChatMessage,
): Partial<AppStore> | null {
  const before = transcriptOf(state, sessionId);
  const after = patchStreaming(before, messageId, patch);
  return after === before ? null : withTranscript(state, sessionId, after);
}

function upsertToolCall(toolCalls: ToolCall[], call: ToolCall): ToolCall[] {
  const exists = toolCalls.some((item) => item.id === call.id);
  return exists
    ? toolCalls.map((item) => (item.id === call.id ? { ...item, ...call } : item))
    : [...toolCalls, call];
}

function pushPreviewState(
  state: Pick<AppStore, "previewHistory" | "previewHistoryIndex">,
  payload: PreviewPayload,
): Partial<AppStore> {
  const head = state.previewHistory.slice(0, state.previewHistoryIndex + 1);
  const last = head[head.length - 1];
  const same =
    last &&
    last.kind === payload.kind &&
    last.url === payload.url &&
    last.filePath === payload.filePath &&
    last.html === payload.html;
  const nextHistory = same ? [...head.slice(0, -1), payload] : [...head, payload].slice(-30);
  return {
    previewItem: payload,
    previewHistory: nextHistory,
    previewHistoryIndex: nextHistory.length - 1,
    previewDrawerOpen: true,
    taskDrawerOpen: false,
  };
}

function omitKey<T>(record: Record<string, T>, key: string): Record<string, T> {
  if (!(key in record)) return record;
  const next = { ...record };
  delete next[key];
  return next;
}

/** Keeps the live output and the start time of a command that is already known. */
function upsertTask(tasks: SessionTask[], task: SessionTask): SessionTask[] {
  const index = tasks.findIndex((item) => item.id === task.id);
  if (index === -1) return [...tasks, task];
  const next = [...tasks];
  next[index] = {
    ...next[index],
    ...task,
    output: next[index].output || task.output,
    startedAt: next[index].startedAt,
  };
  return next;
}

export type ComposerQuote = { id: string; text: string };
export type SideQuestionComposer = {
  quotes: ComposerQuote[];
  draft: string;
} | null;

export type AppUpdateStatus =
  | "idle"
  | "checking"
  | "up-to-date"
  | "available"
  | "downloading"
  | "installing"
  | "ready"
  | "error";

export type AppUpdateState = {
  status: AppUpdateStatus;
  currentVersion: string | null;
  version: string | null;
  notes: string | null;
  pubDate: string | null;
  downloaded: number;
  total: number | null;
  percent: number | null;
  error: string | null;
};

const initialAppUpdate: AppUpdateState = {
  status: "idle",
  currentVersion: null,
  version: null,
  notes: null,
  pubDate: null,
  downloaded: 0,
  total: null,
  percent: null,
  error: null,
};

type AppStore = {
  ready: boolean;
  bootError: string | null;
  sessions: Session[];
  templates: PromptTemplate[];
  servers: McpServer[];
  builtinTools: BuiltinTool[];
  modelConnections: ModelConnection[];
  pi: PiStatus | null;
  userName: string;
  userRole: string;
  projects: Project[];
  skills: Skill[];
  /** Global rules Markdown; project rules live on each `Project`. */
  globalRules: string;
  /** Applied learning proposals keyed by their assistant message id. */
  appliedProposals: Record<string, LearningApplyReport>;
  approvedPlans: Record<string, boolean>;
  planReturnModeBySession: Record<string, "manual" | "smart" | "auto">;
  prompts: PromptRecord[];
  projectContexts: Record<string, ProjectContextBreakdown>;
  /** Masking categories per project id, loaded when project settings open. */
  maskingPolicies: Record<string, MaskingPolicy>;
  /** Global fallback masking policy for chats without a project. */
  globalMaskingPolicy: MaskingPolicy;
  /** Reversible DLP placeholder mappings keyed by session id. */
  sessionVaults: Record<string, VaultEntry[]>;
  /** Per-turn file checkpoints with unified diffs keyed by session id. */
  checkpointsBySession: Record<string, TurnCheckpoint[]>;
  /** Native OS desktop notifications when window is hidden. */
  desktopNotifications: boolean;
  /** When true, chat displays raw masked tokens (`{{PERSON_1}}`) that went to the cloud. */
  showCloudView: boolean;
  /** Local ONNX GLiNER smart entities model status. */
  smartDlpStatus: SmartDlpStatus | null;
  projectsExpanded: boolean;
  slashCommands: SlashCommand[];
  sideQuestions: Record<string, SideQuestion[]>;
  pendingSideQuestion: { sessionId: string; question: string } | null;
  handoffPending: boolean;
  contextStats: Record<string, ContextStats>;
  draftContextStats: ContextStats | null;
  draftContextLoading: boolean;

  activeSessionId: string | null;
  activeProjectId: string | null;
  projectSettingsId: string | null;
  /** Transcript of the visible chat; mirrored from `messagesBySession`. */
  messages: ChatMessage[];
  /** Every transcript this client has loaded or streamed, per session. */
  messagesBySession: Record<string, ChatMessage[]>;
  loadingMessages: boolean;
  activeConnectionId: string;
  activeModelId: string;
  defaultConnectionId: string;
  defaultModelId: string;
  thinkingLevel: ThinkingLevel;
  executionMode: "readonly" | "manual" | "smart" | "auto";
  btwModelId: string;
  fastModelSpec: string;
  oracleModelSpec: string;
  truncateHeadLines: number;
  truncateTailLines: number;
  warmSpare: boolean;
  /** Global UI scale (`1` = 100 %). */
  uiScale: number;
  /** Global UI language (`"en"` or `"ru"`). */
  uiLocale: Locale;
  /** The width the sidebar was dragged to; `clampSidebarWidth` renders it. */
  sidebarWidth: number;
  /** The width the task drawer was dragged to, same contract. */
  taskDrawerWidth: number;
  /** `window.innerWidth`: both panels are clamped against it on every resize. */
  viewportWidth: number;
  dbPath: string;
  sessionMcp: string[];

  runStates: Runs;
  /** Commands of each chat: `bash`, `codemode` and external MCP calls. */
  tasksBySession: Record<string, SessionTask[]>;
  /** Real background OS processes owned by the Rust host, per session. */
  bgTasksBySession: Record<string, SessionTask[]>;
  /** The task the output drawer shows, and whether it is open at all. */
  openTaskId: string | null;
  taskDrawerOpen: boolean;
  taskDrawerWide: boolean;
  /** Built-in Preview / Browser right-hand panel state. */
  previewDrawerOpen: boolean;
  previewDrawerWide: boolean;
  previewItem: PreviewPayload | null;
  previewHistory: PreviewPayload[];
  previewHistoryIndex: number;
  /** Display-only switch for the model's thinking inside the activity block. */
  showActivityThinking: boolean;
  draft: string;
  composerQuotes: ComposerQuote[];
  sideQuestionComposer: SideQuestionComposer;
  attachments: Attachment[];
  search: string;
  filterMcp: string | null;
  panel: Panel;
  settingsSection: SettingsSectionId;
  commandPaletteOpen: boolean;
  pendingScrollMessageId: string | null;
  exportChatSessionId: string | null;
  appUpdate: AppUpdateState;
  theme: Theme;

  init: () => Promise<void>;
  hasAnyBusySession: () => boolean;
  checkAppUpdate: (options?: { silent?: boolean }) => Promise<void>;
  installAppUpdate: () => Promise<void>;
  restartToApplyUpdate: () => Promise<void>;
  selectSession: (id: string) => Promise<void>;
  jumpToMessage: (sessionId: string, messageId: string) => Promise<void>;
  clearPendingScrollMessage: () => void;
  selectProject: (id: string | null) => Promise<void>;
  openProjectSettings: (id: string) => Promise<void>;
  closeProjectSettings: () => void;
  toggleProjectsExpanded: () => void;
  newChat: () => void;
  newStandaloneChat: () => void;
  setDraft: (draft: string) => void;
  addComposerQuote: (text: string) => void;
  removeComposerQuote: (id: string) => void;
  clearComposerQuotes: () => void;
  openSideQuestionComposer: (quoteText?: string) => void;
  setSideQuestionDraft: (draft: string) => void;
  removeSideQuestionQuote: (id: string) => void;
  closeSideQuestionComposer: () => void;
  submitSideQuestionComposer: () => Promise<void>;
  setSearch: (value: string) => void;
  setFilterMcp: (id: string | null) => void;
  openPanel: (panel: Exclude<Panel, null>) => void;
  openSettingsSection: (section: SettingsSectionId) => void;
  setSettingsSection: (section: SettingsSectionId) => void;
  closePanel: () => void;
  openCommandPalette: () => void;
  closeCommandPalette: () => void;
  toggleCommandPalette: () => void;
  openExportChat: (sessionId: string) => void;
  closeExportChat: () => void;
  refreshSessionCheckpoints: (sessionId: string) => Promise<void>;
  rollbackCheckpoint: (sessionId: string, checkpointId: string) => Promise<void>;
  forkSession: (sessionId: string, messageId: string) => Promise<void>;
  editAndResendMessage: (sessionId: string, messageId: string, newContent: string) => Promise<void>;
  regenerateAssistantMessage: (sessionId: string, assistantMessageId: string) => Promise<void>;
  setDesktopNotifications: (enabled: boolean) => Promise<void>;
  toggleTheme: () => void;

  createProject: (name: string, description?: string) => Promise<void>;
  updateProject: (id: string, input: UpdateProjectInput) => Promise<void>;
  deleteProject: (id: string) => Promise<void>;
  addProjectFolder: (id: string, path: string) => Promise<void>;
  removeProjectFolder: (id: string, path: string) => Promise<void>;
  toggleProjectSkill: (projectId: string, skillId: string, enabled: boolean) => Promise<boolean>;
  toggleGlobalSkill: (skillId: string, enabled: boolean) => Promise<boolean>;
  forkProjectSkill: (projectId: string, skillId: string) => Promise<void>;
  importProjectSkill: (
    projectId: string,
    sourcePath: string,
    slug?: string | null,
  ) => Promise<void>;
  updateProjectSkill: (projectId: string, input: UpdateSkillInput) => Promise<Skill>;
  deleteProjectSkill: (projectId: string, skillId: string) => Promise<void>;
  setProjectRuleFileEnabled: (
    projectId: string,
    path: string,
    enabled: boolean,
  ) => Promise<void>;
  setProjectInheritGlobalRules: (projectId: string, inherit: boolean) => Promise<void>;
  saveProjectProfile: (projectId: string, input: UpdateProjectInput) => Promise<void>;
  moveSession: (sessionId: string, projectId: string | null) => Promise<void>;
  refreshProjectContext: (projectId: string) => Promise<void>;
  refreshMaskingPolicy: (projectId: string) => Promise<void>;
  setProjectMasking: (projectId: string, policy: MaskingPolicy) => Promise<void>;
  refreshGlobalMaskingPolicy: () => Promise<void>;
  setGlobalMaskingPolicy: (policy: MaskingPolicy) => void;
  refreshSessionVault: (sessionId: string) => Promise<void>;
  addVaultTerm: (sessionId: string, original: string, category?: string) => Promise<void>;
  removeVaultEntry: (sessionId: string, token: string) => Promise<void>;
  clearSessionVault: (sessionId: string) => Promise<void>;
  toggleShowCloudView: () => void;
  refreshSmartDlpStatus: () => Promise<void>;
  refreshSlashCommands: () => Promise<void>;
  /** Authoritative global enablement from `list_skills(None)`. */
  refreshGlobalSkills: () => Promise<void>;
  /** Reloads global skills plus the active project's scoped skills. */
  refreshSkills: () => Promise<void>;
  setGlobalRules: (markdown: string) => Promise<void>;
  applyLearningProposal: (
    sessionId: string,
    messageId: string,
    proposalJson: string,
  ) => Promise<LearningApplyReport>;
  /** `projectId = null` lists global prompts only. */
  refreshPrompts: (projectId?: string | null) => Promise<void>;
  createPrompt: (input: CreatePromptInput) => Promise<void>;
  updatePrompt: (input: UpdatePromptInput) => Promise<void>;
  deletePrompt: (promptId: string) => Promise<void>;
  setGoal: (goal: string | null) => Promise<void>;
  askSideQuestion: (question: string) => Promise<void>;
  askOracle: (question: string) => Promise<void>;
  startPlanTurn: (task: string) => Promise<void>;
  approvePlan: (sessionId: string, messageId: string, editedPlan: string) => Promise<void>;
  revisePlan: (sessionId: string, feedback: string) => Promise<void>;
  saveModelConnection: (input: ModelConnectionInput) => Promise<ModelConnection | null>;
  discoverProviderModels: (connectionId: string) => Promise<PiCatalogModel[]>;
  deleteModelConnection: (id: string) => Promise<void>;
  fetchRemoteModels: (
    baseUrl: string,
    apiKey: string,
    protocol: string,
    connectionId?: string | null,
  ) => Promise<string[]>;
  setBtwModel: (id: string) => Promise<void>;
  setFastModel: (spec: string) => Promise<void>;
  setOracleModel: (spec: string) => Promise<void>;
  setDefaultModel: (connectionId: string, modelId: string) => Promise<void>;
  setTruncation: (head: number, tail: number) => Promise<void>;
  setWarmSpare: (enabled: boolean) => Promise<void>;
  /** Validates locally, persists, and returns false when the backend refuses. */
  setUiScale: (scale: number) => Promise<boolean>;
  /** Validates locally, persists, and switches the active UI locale. */
  setUiLocale: (locale: Locale) => Promise<boolean>;
  /** Stores and applies a dragged sidebar width, clamped to this viewport. */
  setSidebarWidth: (width: number) => void;
  /** Stores and applies a dragged drawer width, leaving the expand button alone. */
  setTaskDrawerWidth: (width: number) => void;
  setTaskDrawerWide: (wide: boolean) => void;
  setViewportWidth: (width: number) => void;

  send: (text?: string) => Promise<void>;
  cancel: () => Promise<void>;
  /** Opens one command or background task in the output drawer. */
  openTask: (sessionId: string, taskId: string) => void;
  refreshBackgroundTasks: (sessionId: string) => Promise<void>;
  killBackgroundTask: (sessionId: string, taskId: string) => Promise<void>;
  closeTaskDrawer: () => void;
  toggleTaskDrawerWide: () => void;
  openPreviewDrawer: () => void;
  closePreviewDrawer: () => void;
  setPreviewDrawerWide: (wide: boolean) => void;
  togglePreviewDrawerWide: () => void;
  openPreviewTarget: (target: string, title?: string, sessionId?: string) => Promise<void>;
  openInlineHtmlPreview: (html: string, title?: string) => void;
  previewBack: () => void;
  previewForward: () => void;
  setShowActivityThinking: (visible: boolean) => void;
  approveTool: (
    sessionId: string,
    approvalId: string,
    approved: boolean,
    rememberScope?: boolean,
  ) => Promise<void>;
  /** The approval that blocks this chat, if any. Scoped per session. */
  currentApproval: (id: string) => Approval | null;
  sessionStatus: (id: string) => SessionStatus;
  isSessionBusy: (id: string) => boolean;
  /** The text this session has streamed so far, regardless of the visible chat. */
  bufferedText: (id: string) => string;
  /**
   * Reloads one session's settled history, side questions and context stats.
   * `keepMessageId` preserves a just-finished message the backend has not
   * committed yet, so a reconciliation never blanks the answer.
   */
  refreshSessionHistory: (id: string, keepMessageId?: string) => Promise<void>;

  togglePin: (id: string) => Promise<void>;
  removeSession: (id: string) => Promise<void>;
  /** Persists a user-chosen chat title; false when the backend refused it. */
  renameSession: (id: string, title: string) => Promise<boolean>;
  /** Starts an empty chat bound to this project (the sidebar `+`). */
  newChatInProject: (projectId: string) => Promise<void>;
  /** Persists a user-chosen project name; false when the backend refused it. */
  renameProject: (projectId: string, name: string) => Promise<boolean>;

  toggleServer: (id: string) => Promise<void>;
  toggleSessionMcp: (id: string) => Promise<void>;
  checkHealth: (id: string) => Promise<void>;
  saveMcpServer: (input: McpServerInput) => Promise<void>;
  /** Manual import: appends/reconciles the returned managed servers. */
  importMcpJson: (json: string) => Promise<McpServer[]>;
  removeMcpServer: (id: string) => Promise<void>;
  toggleBuiltinTool: (id: string, enabled: boolean) => Promise<void>;
  setModel: (connectionId: string, modelId: string) => Promise<void>;
  setThinking: (level: ThinkingLevel) => Promise<void>;
  setExecutionMode: (mode: "readonly" | "manual" | "smart" | "auto") => Promise<void>;

  addAttachments: () => Promise<void>;
  attachPaths: (paths: string[]) => Promise<void>;
  removeAttachment: (path: string) => void;

  refreshPi: () => Promise<void>;
  refreshContextStats: (sessionId: string) => Promise<void>;
  refreshContextPreview: () => Promise<void>;
  compactContext: () => Promise<void>;
  handoffSession: (focus?: string) => Promise<void>;
  createWorktree: (branchHint?: string) => Promise<void>;
  mergeWorktree: (commitMessage?: string) => Promise<void>;
  discardWorktree: () => Promise<void>;
  insertTemplate: (template: PromptTemplate) => void;
};

let unsubscribe: (() => void) | null = null;
let unsubscribeVault: (() => void) | null = null;
let unsubscribeBgTasks: (() => void) | null = null;
let unsubscribeCheckpoints: (() => void) | null = null;
let unsubscribeAppUpdate: (() => void) | null = null;
let unsubscribePreviewOpen: (() => void) | null = null;
let initializing = false;

function notifyDesktop(title: string, body: string, enabled: boolean): void {
  if (!enabled) return;
  if (typeof document === "undefined" || !document.hidden) return;
  if (typeof Notification === "undefined" || Notification.permission !== "granted") return;
  try {
    new Notification(title, { body });
  } catch {
    // Ignore platform notification runtime errors.
  }
}

async function ensureSession(
  get: () => AppStore,
  set: (partial: Partial<AppStore>) => void,
): Promise<Session | null> {
  const currentId = get().activeSessionId;
  if (currentId) {
    const existing = get().sessions.find((item) => item.id === currentId);
    if (existing) return existing;
  }
  try {
    const session = await api.createSession({
      connectionId: get().activeConnectionId,
      modelId: get().activeModelId,
      thinkingLevel: get().thinkingLevel,
      executionMode: get().executionMode,
      mcpIds: get().sessionMcp,
      projectId: get().activeProjectId,
    });
    set({
      sessions: [session, ...get().sessions],
      activeSessionId: session.id,
      activeConnectionId: session.connectionId,
      activeModelId: session.modelId,
      thinkingLevel: session.thinkingLevel as ThinkingLevel,
      executionMode: session.executionMode as "readonly" | "manual" | "smart" | "auto",
      sessionMcp: session.mcpIds,
      projects: get().projects.map((project) =>
        project.id === session.projectId
          ? { ...project, chatCount: project.chatCount + 1 }
          : project,
      ),
    });
    return session;
  } catch (error) {
    toast.error(t("store.createSessionError"), {
      description: error instanceof Error ? error.message : String(error),
    });
    return null;
  }
}

function slashArgument(text: string, name: string): string | null {
  const match = text.match(new RegExp(`^/${name}(?:\\s+([\\s\\S]*))?$`, "i"));
  return match ? (match[1] ?? "").trim() : null;
}

type ComposerState = Pick<
  AppStore,
  "activeConnectionId" | "activeModelId" | "thinkingLevel" | "executionMode"
>;

/**
 * The composer fields an empty chat in `projectId` starts from. Every entry
 * point that changes the active project without a session (bootstrap, new
 * chat, project switch, profile edits) seeds through this one helper.
 */
function composerStateForProject(
  state: Pick<
    AppStore,
    "projects" | "defaultConnectionId" | "defaultModelId" | "modelConnections"
  >,
  projectId: string | null,
): ComposerState {
  const project = projectId
    ? state.projects.find((item) => item.id === projectId)
    : undefined;
  const defaults = composerDefaultsForProject({
    project,
    globalConnectionId: state.defaultConnectionId,
    globalModelId: state.defaultModelId,
    connections: state.modelConnections,
  });
  return {
    activeConnectionId: defaults.connectionId,
    activeModelId: defaults.modelId,
    thinkingLevel: defaults.thinkingLevel,
    executionMode: defaults.executionMode,
  };
}

/**
 * The single admission rule for attachments. The paperclip and the drag-and-drop
 * both end here, so a dropped file is judged exactly like a picked one: an
 * oversized image never reaches the composer, and a path already attached is
 * not appended twice.
 */
function admitAttachments(
  current: Attachment[],
  incoming: Attachment[],
): { next: Attachment[]; oversized: Attachment[] } {
  const oversized = incoming.filter((file) => api.isOversizedImage(file));
  const usable = incoming.filter((file) => !api.isOversizedImage(file));
  const existing = new Set(current.map((item) => item.path));
  return {
    oversized,
    next: [...current, ...usable.filter((file) => !existing.has(file.path))],
  };
}

function toastOversized(files: Attachment[]): void {
  const limitMiB = Math.round(api.MAX_IMAGE_BYTES / 1024 / 1024);
  toast.error(t("store.imageTooLarge"), {
    description: t("store.imageTooLargeDescription", {
      files: files.map((file) => file.name).join(", "),
      limit: limitMiB,
    }),
  });
}

export const useApp = create<AppStore>()((set, get) => ({
  ready: false,
  bootError: null,
  sessions: [],
  templates: [],
  servers: [],
  builtinTools: [],
  modelConnections: [],
  pi: null,
  userName: "",
  userRole: "",
  projects: [],
  skills: [],
  globalRules: "",
  appliedProposals: {},
  approvedPlans: {},
  planReturnModeBySession: {},
  prompts: [],
  projectContexts: {},
  maskingPolicies: {},
  globalMaskingPolicy: defaultMaskingPolicy,
  sessionVaults: {},
  checkpointsBySession: {},
  desktopNotifications: false,
  showCloudView: false,
  smartDlpStatus: null,
  projectsExpanded: false,
  slashCommands: [],
  sideQuestions: {},
  pendingSideQuestion: null,
  handoffPending: false,
  contextStats: {},
  draftContextStats: null,
  draftContextLoading: false,

  activeSessionId: null,
  activeProjectId: null,
  projectSettingsId: null,
  messages: [],
  messagesBySession: {},
  loadingMessages: false,
  activeConnectionId: "",
  activeModelId: "",
  defaultConnectionId: "",
  defaultModelId: "",
  thinkingLevel: "medium",
  executionMode: "smart",
  btwModelId: "",
  fastModelSpec: "",
  oracleModelSpec: "",
  truncateHeadLines: 80,
  truncateTailLines: 120,
  warmSpare: false,
  uiScale: 1,
  uiLocale: "en",
  sidebarWidth: initialSidebarWidth(),
  taskDrawerWidth: initialTaskDrawerWidth(),
  viewportWidth: initialViewportWidth(),
  dbPath: "",
  sessionMcp: [],

  runStates: {},
  tasksBySession: {},
  bgTasksBySession: {},
  openTaskId: null,
  taskDrawerOpen: false,
  taskDrawerWide: false,
  previewDrawerOpen: false,
  previewDrawerWide: false,
  previewItem: null,
  previewHistory: [],
  previewHistoryIndex: -1,
  showActivityThinking: initialShowThinking(),
  draft: "",
  composerQuotes: [],
  sideQuestionComposer: null,
  attachments: [],
  search: "",
  filterMcp: null,
  panel: null,
  settingsSection: "connections",
  commandPaletteOpen: false,
  pendingScrollMessageId: null,
  exportChatSessionId: null,
  appUpdate: initialAppUpdate,
  theme: initialTheme(),

  init: async () => {
    if (get().ready || get().bootError || initializing) return;
    initializing = true;
    applyTheme(get().theme);
    try {
      const data = await api.getBootstrap();
      const activeProjectId = data.projects[0]?.id ?? null;
      const activeProject = data.projects.find((project) => project.id === activeProjectId);
      const defaultMcp = activeProject
        ? activeProject.mcpIds.filter((id) =>
            data.mcpServers.some((server) => server.id === id && server.enabled),
          )
        : data.mcpServers.filter((server) => server.enabled).map((server) => server.id);
      set({
        ready: true,
        sessions: data.sessions,
        templates: data.templates,
        servers: data.mcpServers,
        builtinTools: data.builtinTools,
        modelConnections: data.modelConnections,
        pi: data.pi,
        userName: data.userName,
        userRole: data.userRole,
        defaultConnectionId: data.activeConnectionId,
        defaultModelId: data.activeModelId,
        btwModelId: data.btwModelId,
        fastModelSpec: data.fastModelSpec,
        oracleModelSpec: data.oracleModelSpec,
        truncateHeadLines: data.truncateHeadLines,
        truncateTailLines: data.truncateTailLines,
        warmSpare: data.warmSpare,
        uiScale: data.uiScale,
        uiLocale: isLocale(data.uiLocale) ? data.uiLocale : "en",
        projects: data.projects,
        skills: data.skills,
        globalRules: data.globalRulesMarkdown,
        appliedProposals: data.appliedProposals,
        prompts: [],
        dbPath: data.dbPath,
        activeProjectId,
        sessionMcp: defaultMcp,
      });
      set(composerStateForProject(get(), activeProjectId));
      setLocale(get().uiLocale);

      if (activeProjectId) {
        void get().refreshProjectContext(activeProjectId);
      }
      // Bootstrap's `skills` is a merged project view and reports global
      // enablement as false; reload the authoritative global list.
      void get().refreshGlobalSkills();
      void get().refreshSlashCommands();
      void get().refreshGlobalMaskingPolicy();
      void get().refreshSmartDlpStatus();
      void api
        .getDesktopNotifications()
        .then((enabled) => set({ desktopNotifications: enabled }))
        .catch(() => {});

      if (!unsubscribe) {
        unsubscribe = await api.onPiEvents((payload) => handlePiEvents(payload, get, set));
      }
      if (!unsubscribeVault) {
        unsubscribeVault = await api.onSessionVaultUpdated(({ sessionId, entries }) => {
          set((state) => ({
            sessionVaults: { ...state.sessionVaults, [sessionId]: entries },
          }));
        });
      }
      if (!unsubscribeCheckpoints) {
        unsubscribeCheckpoints = await api.onCheckpointCreated(({ sessionId, checkpoint }) => {
          set((state) => {
            const current = state.checkpointsBySession[sessionId] ?? [];
            if (current.some((item) => item.id === checkpoint.id)) return state;
            return {
              checkpointsBySession: {
                ...state.checkpointsBySession,
                [sessionId]: [checkpoint, ...current],
              },
            };
          });
        });
      }
      if (!unsubscribeBgTasks) {
        unsubscribeBgTasks = await api.onBgTaskEvent((event) =>
          handleBgTaskEvent(event, get, set),
        );
      }
      if (!unsubscribeAppUpdate && typeof api.onAppUpdateProgress === "function") {
        unsubscribeAppUpdate = await api.onAppUpdateProgress((progress) => {
          set((state) => ({
            appUpdate: {
              ...state.appUpdate,
              status: progress.stage,
              version: progress.version || state.appUpdate.version,
              downloaded: progress.downloaded,
              total: progress.total ?? state.appUpdate.total,
              percent: progress.percent ?? state.appUpdate.percent,
              error: null,
            },
          }));
        });
      }
      if (!unsubscribePreviewOpen && typeof api.onPreviewOpen === "function") {
        unsubscribePreviewOpen = await api.onPreviewOpen((payload) => {
          // Only open/replace the Preview pane when the event belongs to the
          // active chat (or has no session scope), so a background agent never
          // hijacks the user's current workspace or closes its TaskOutputDrawer.
          const activeId = get().activeSessionId;
          if (payload.sessionId && activeId && payload.sessionId !== activeId) {
            return;
          }
          set((state) => pushPreviewState(state, payload));
        });
      }
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      initializing = false;
      set({ bootError: message });
      toast.error(t("store.initError"), { description: message });
    }
  },

  hasAnyBusySession: () => Object.values(get().runStates).some(runBusy),

  checkAppUpdate: async (options) => {
    const silent = Boolean(options?.silent);
    const current = get().appUpdate;
    if (
      current.status === "downloading" ||
      current.status === "installing" ||
      current.status === "ready"
    ) {
      return;
    }
    if (!silent) {
      set({
        appUpdate: {
          ...current,
          status: "checking",
          error: null,
        },
      });
    }
    try {
      const info = await api.checkAppUpdate();
      if (info.available && info.version) {
        set({
          appUpdate: {
            status: "available",
            currentVersion: info.currentVersion,
            version: info.version,
            notes: info.notes ?? null,
            pubDate: info.pubDate ?? null,
            downloaded: 0,
            total: null,
            percent: null,
            error: null,
          },
        });
      } else {
        set((state) => ({
          appUpdate: {
            ...initialAppUpdate,
            status: silent ? (state.appUpdate.status === "up-to-date" ? "up-to-date" : "idle") : "up-to-date",
            currentVersion: info.currentVersion,
          },
        }));
      }
    } catch (error) {
      if (silent) return;
      const message = error instanceof Error ? error.message : String(error);
      set((state) => ({
        appUpdate: {
          ...state.appUpdate,
          status: "error",
          error: message,
        },
      }));
    }
  },

  installAppUpdate: async () => {
    const current = get().appUpdate;
    if (current.status === "downloading" || current.status === "installing") return;
    if (get().hasAnyBusySession()) {
      toast.error(t("update.busyGuard"));
      return;
    }
    set({
      appUpdate: {
        ...current,
        status: "downloading",
        downloaded: 0,
        total: null,
        percent: 0,
        error: null,
      },
    });
    try {
      const info = await api.installAppUpdate();
      set((state) => ({
        appUpdate: {
          ...state.appUpdate,
          status: "ready",
          version: info.version ?? state.appUpdate.version,
          percent: 100,
          error: null,
        },
      }));
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      set((state) => ({
        appUpdate: {
          ...state.appUpdate,
          status: state.appUpdate.version ? "available" : "error",
          error: message,
        },
      }));
      toast.error(t("update.installError"), { description: message });
    }
  },

  restartToApplyUpdate: async () => {
    if (get().hasAnyBusySession()) {
      toast.error(t("update.busyGuard"));
      return;
    }
    try {
      await api.restartApp();
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      toast.error(t("update.restartError"), { description: message });
    }
  },

  selectSession: async (id) => {
    if (get().activeSessionId === id) return;
    const session = get().sessions.find((item) => item.id === id);
    const cached = get().messagesBySession[id];
    const busy = get().isSessionBusy(id);
    set({
      activeSessionId: id,
      activeProjectId: session?.projectId ?? null,
      projectSettingsId: null,
      pendingScrollMessageId: null,
      taskDrawerOpen: false,
      openTaskId: null,
      // A transcript already in memory shows at once, so switching back never
      // blanks a chat whose text is still known. A live turn with nothing cached
      // has neither history to show nor anything reloadable yet (the turn owns
      // its transcript), so it shows the skeleton instead of a lying empty state.
      messages: cached ?? [],
      loadingMessages: cached === undefined || (busy && cached.length === 0),
      attachments: [],
      composerQuotes: [],
      sideQuestionComposer: null,
      sessionMcp: session?.mcpIds ?? [],
      pendingSideQuestion: null,
      activeConnectionId: session?.connectionId ?? get().defaultConnectionId,
      activeModelId: session?.modelId ?? get().defaultModelId,
      thinkingLevel: (session?.thinkingLevel as ThinkingLevel) ?? "medium",
      executionMode: (session?.executionMode as "readonly" | "manual" | "smart" | "auto") ?? "smart",
    });
    if (session?.projectId) {
      void get().refreshProjectContext(session.projectId);
      if (!get().maskingPolicies[session.projectId]) {
        void get().refreshMaskingPolicy(session.projectId);
      }
    }
    void get().refreshSessionVault(id);
    void get().refreshSessionCheckpoints(id);
    void get().refreshBackgroundTasks(id);
    void get().refreshSlashCommands();
    // A live turn owns its transcript: SQLite only knows the settled part, and
    // reloading now would drop the in-flight placeholder and its buffer.
    if (get().isSessionBusy(id)) return;
    await get().refreshSessionHistory(id);
  },

  jumpToMessage: async (sessionId, messageId) => {
    if (get().activeSessionId !== sessionId) {
      await get().selectSession(sessionId);
    } else if (
      !get().messages.some((message) => message.id === messageId) &&
      !get().isSessionBusy(sessionId)
    ) {
      await get().refreshSessionHistory(sessionId);
    }
    if (get().activeSessionId === sessionId) {
      set({ projectSettingsId: null, pendingScrollMessageId: messageId });
    }
  },

  clearPendingScrollMessage: () => {
    set({ pendingScrollMessageId: null });
  },

  newChat: () => {
    const project = get().projects.find((item) => item.id === get().activeProjectId);
    const enabled = new Set(
      get().servers.filter((server) => server.enabled).map((server) => server.id),
    );
    const projectMcp = project?.mcpIds.filter((id) => enabled.has(id)) ?? [];
    set({
      ...composerStateForProject(get(), get().activeProjectId),
      activeSessionId: null,
      projectSettingsId: null,
      pendingScrollMessageId: null,
      messages: [],
      draft: "",
      composerQuotes: [],
      sideQuestionComposer: null,
      attachments: [],
      loadingMessages: false,
      pendingSideQuestion: null,
      sessionMcp:
        projectMcp.length > 0
          ? projectMcp
          : project
            ? []
            : Array.from(enabled),
    });
  },

  newStandaloneChat: () => {
    const enabled = Array.from(
      new Set(get().servers.filter((server) => server.enabled).map((server) => server.id)),
    );
    set({
      ...composerStateForProject(get(), null),
      activeProjectId: null,
      activeSessionId: null,
      projectSettingsId: null,
      pendingScrollMessageId: null,
      messages: [],
      draft: "",
      composerQuotes: [],
      sideQuestionComposer: null,
      attachments: [],
      loadingMessages: false,
      pendingSideQuestion: null,
      sessionMcp: enabled,
    });
    void get().refreshSlashCommands();
  },

  setDraft: (draft) => set({ draft }),

  addComposerQuote: (rawText) => {
    const text = rawText.trim();
    if (!text) return;
    set((state) => {
      if (state.composerQuotes.some((item) => item.text === text)) return {};
      return {
        composerQuotes: [
          ...state.composerQuotes,
          { id: `q-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`, text },
        ],
      };
    });
  },

  removeComposerQuote: (id) =>
    set((state) => ({
      composerQuotes: state.composerQuotes.filter((item) => item.id !== id),
    })),

  clearComposerQuotes: () => set({ composerQuotes: [] }),

  openSideQuestionComposer: (rawQuote) => {
    const quote = rawQuote?.trim() ?? "";
    set((state) => {
      const current = state.sideQuestionComposer ?? { quotes: [], draft: "" };
      if (!quote || current.quotes.some((item) => item.text === quote)) {
        return { sideQuestionComposer: current };
      }
      return {
        sideQuestionComposer: {
          ...current,
          quotes: [
            ...current.quotes,
            { id: `sq-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`, text: quote },
          ],
        },
      };
    });
  },

  setSideQuestionDraft: (draft) =>
    set((state) =>
      state.sideQuestionComposer
        ? { sideQuestionComposer: { ...state.sideQuestionComposer, draft } }
        : {},
    ),

  removeSideQuestionQuote: (id) =>
    set((state) => {
      const current = state.sideQuestionComposer;
      if (!current) return {};
      return {
        sideQuestionComposer: {
          ...current,
          quotes: current.quotes.filter((item) => item.id !== id),
        },
      };
    }),

  closeSideQuestionComposer: () => set({ sideQuestionComposer: null }),

  submitSideQuestionComposer: async () => {
    const current = get().sideQuestionComposer;
    if (!current) return;
    const rawDraft = current.draft.trim();
    if (!rawDraft) return;
    const question = composeWithQuotes(
      current.quotes.map((item) => item.text),
      rawDraft,
    );
    set({ sideQuestionComposer: null });
    await get().askSideQuestion(question);
  },
  setSearch: (search) => set({ search }),
  setFilterMcp: (filterMcp) => set({ filterMcp }),
  openPanel: (panel) => set({ panel }),
  openSettingsSection: (settingsSection) => set({ panel: "settings", settingsSection }),
  setSettingsSection: (settingsSection) => set({ settingsSection }),
  closePanel: () => set({ panel: null }),
  openCommandPalette: () => set({ commandPaletteOpen: true }),
  closeCommandPalette: () => set({ commandPaletteOpen: false }),
  toggleCommandPalette: () =>
    set((state) => ({ commandPaletteOpen: !state.commandPaletteOpen })),
  openExportChat: (exportChatSessionId) => set({ exportChatSessionId }),
  closeExportChat: () => set({ exportChatSessionId: null }),

  refreshSessionCheckpoints: async (sessionId) => {
    try {
      const list = await api.listSessionCheckpoints(sessionId);
      set((state) => ({
        checkpointsBySession: { ...state.checkpointsBySession, [sessionId]: list },
      }));
    } catch {
      // Non-critical refresh.
    }
  },

  rollbackCheckpoint: async (_sessionId, checkpointId) => {
    try {
      const count = await api.rollbackCheckpoint(checkpointId);
      toast.success(t("chat.diff.rollbackSuccess", { count }));
    } catch (error) {
      toast.error(t("chat.diff.rollbackError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  forkSession: async (sessionId, messageId) => {
    try {
      const forked = await api.forkSession(sessionId, messageId);
      const sessions = await api.listSessions();
      set({ sessions });
      await get().selectSession(forked.id);
      toast.success(t("chat.message.forkedToast"));
    } catch (error) {
      toast.error(t("chat.message.forkError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  handoffSession: async (focus) => {
    const sessionId = get().activeSessionId;
    if (!sessionId || get().isSessionBusy(sessionId) || get().handoffPending) return;
    if (transcriptOf(get(), sessionId).length === 0) {
      toast.message(t("store.handoffEmpty"));
      return;
    }
    set({ handoffPending: true });
    const toastId = toast.loading(t("store.handoffLoading"));
    try {
      const result = await api.handoffSession(sessionId, focus?.trim() || undefined);
      const sessions = await api.listSessions();
      set({ sessions });
      await get().selectSession(result.session.id);
      set({ draft: result.brief, handoffPending: false });
      toast.success(t("store.handoffSuccess"), { id: toastId });
    } catch (error) {
      set({ handoffPending: false });
      toast.error(t("store.handoffError"), {
        id: toastId,
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  createWorktree: async (branchHint) => {
    const session = await ensureSession(get, set);
    if (!session || get().isSessionBusy(session.id)) return;
    try {
      const updated = await api.createSessionWorktree(session.id, branchHint);
      set({
        sessions: get().sessions.map((item) => (item.id === updated.id ? updated : item)),
      });
      toast.success(t("store.worktreeCreated", { branch: updated.worktreeBranch ?? "" }));
    } catch (error) {
      toast.error(t("store.worktreeCreateError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  mergeWorktree: async (commitMessage) => {
    const sessionId = get().activeSessionId;
    if (!sessionId || get().isSessionBusy(sessionId)) return;
    try {
      const updated = await api.mergeSessionWorktree(sessionId, commitMessage);
      set({
        sessions: get().sessions.map((item) => (item.id === updated.id ? updated : item)),
      });
      toast.success(t("store.worktreeMerged"));
    } catch (error) {
      toast.error(t("store.worktreeMergeError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  discardWorktree: async () => {
    const sessionId = get().activeSessionId;
    if (!sessionId || get().isSessionBusy(sessionId)) return;
    try {
      const updated = await api.discardSessionWorktree(sessionId);
      set({
        sessions: get().sessions.map((item) => (item.id === updated.id ? updated : item)),
      });
      toast.success(t("store.worktreeDiscarded"));
    } catch (error) {
      toast.error(t("store.worktreeDiscardError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  editAndResendMessage: async (sessionId, messageId, newContent) => {
    const trimmed = newContent.trim();
    if (!trimmed || get().isSessionBusy(sessionId)) return;
    try {
      await api.truncateSessionFromMessage(sessionId, messageId);
      await get().refreshSessionHistory(sessionId);
      if (get().activeSessionId !== sessionId) {
        await get().selectSession(sessionId);
      }
      await get().send(trimmed);
    } catch (error) {
      toast.error(t("store.sendPromptError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  regenerateAssistantMessage: async (sessionId, assistantMessageId) => {
    if (get().isSessionBusy(sessionId)) return;
    const transcript =
      get().activeSessionId === sessionId
        ? get().messages
        : (get().messagesBySession[sessionId] ?? []);
    const idx = transcript.findIndex((msg) => msg.id === assistantMessageId);
    if (idx <= 0) return;
    let targetUserMsg: ChatMessage | undefined;
    for (let i = idx - 1; i >= 0; i--) {
      if (transcript[i]?.role === "user") {
        targetUserMsg = transcript[i];
        break;
      }
    }
    if (!targetUserMsg || (!targetUserMsg.content.trim() && targetUserMsg.attachments.length === 0)) {
      return;
    }
    try {
      await api.truncateSessionFromMessage(sessionId, targetUserMsg.id);
      await get().refreshSessionHistory(sessionId);
      if (get().activeSessionId !== sessionId) {
        await get().selectSession(sessionId);
      }
      await get().send(targetUserMsg.content);
    } catch (error) {
      toast.error(t("store.sendPromptError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  setDesktopNotifications: async (enabled) => {
    if (
      enabled &&
      typeof Notification !== "undefined" &&
      Notification.permission === "default"
    ) {
      try {
        await Notification.requestPermission();
      } catch {
        // Ignore permission prompt errors in non-browser WebViews.
      }
    }
    const saved = await api.setDesktopNotifications(enabled);
    set({ desktopNotifications: saved });
  },

  openTask: (sessionId, taskId) => {
    const bgTasks = get().bgTasksBySession[sessionId] ?? [];
    if (bgTasks.some((task) => task.id === taskId)) {
      set({ openTaskId: taskId, taskDrawerOpen: true, previewDrawerOpen: false });
      return;
    }
    const tasks = get().tasksBySession[sessionId] ?? [];
    if (!tasks.some((task) => task.id === taskId)) {
      // A command from an earlier turn is still in the transcript: the drawer
      // rebuilds it from the call instead of refusing to open.
      const call = transcriptOf(get(), sessionId)
        .flatMap((message) => message.toolCalls)
        .find((item) => item.id === taskId);
      // An unknown id has nothing to show; an empty drawer would be a lie.
      if (!call) return;
      const task = taskOf(call);
      const rebuilt = settleTask(
        task,
        task.status,
        call.durationMs ?? undefined,
        resultTextOf(call),
      );
      set({
        tasksBySession: { ...get().tasksBySession, [sessionId]: [...tasks, rebuilt] },
      });
    }
    set({ openTaskId: taskId, taskDrawerOpen: true, previewDrawerOpen: false });
  },
  refreshBackgroundTasks: async (sessionId) => {
    try {
      const list = await api.listBackgroundTasks(sessionId);
      set((state) => ({
        bgTasksBySession: {
          ...state.bgTasksBySession,
          [sessionId]: list.map(sessionTaskFromBackground),
        },
      }));
    } catch {
      // Non-fatal in tests / web preview without Tauri runtime.
    }
  },
  killBackgroundTask: async (sessionId, taskId) => {
    try {
      await api.killBackgroundTask(sessionId, taskId);
    } catch (error) {
      toast.error(messageOf(error));
    }
  },
  closeTaskDrawer: () => set({ taskDrawerOpen: false }),
  toggleTaskDrawerWide: () => set({ taskDrawerWide: !get().taskDrawerWide }),
  openPreviewDrawer: () => set({ previewDrawerOpen: true, taskDrawerOpen: false }),
  closePreviewDrawer: () => set({ previewDrawerOpen: false }),
  setPreviewDrawerWide: (wide) => set({ previewDrawerWide: wide }),
  togglePreviewDrawerWide: () => set({ previewDrawerWide: !get().previewDrawerWide }),
  openPreviewTarget: async (rawTarget, title, explicitSessionId) => {
    const target = rawTarget.trim();
    if (!target) return;
    const pushItem = (payload: PreviewPayload) => {
      set((state) => pushPreviewState(state, payload));
    };
    const isHttp = /^https?:\/\//i.test(target);
    const sessionId = explicitSessionId ?? get().activeSessionId;
    if (isHttp && !sessionId) {
      let displayTitle = title?.trim() || target;
      try {
        const parsed = new URL(target);
        if (!title?.trim()) displayTitle = parsed.host || target;
      } catch {
        toast.error(t("preview.invalidUrl"));
        return;
      }
      pushItem({
        sessionId: "",
        kind: "url",
        url: target,
        title: displayTitle,
        filePath: null,
      });
      return;
    }
    if (!sessionId) {
      toast.error(t("preview.requiresSession"));
      return;
    }
    try {
      const payload = await api.openPreview(sessionId, target, title);
      pushItem(payload);
    } catch (error) {
      toast.error(t("preview.openError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },
  openInlineHtmlPreview: (html, title) => {
    const payload: PreviewPayload = {
      sessionId: get().activeSessionId ?? "",
      kind: "html",
      html,
      title: title?.trim() || t("preview.inlineHtmlTitle"),
      filePath: null,
    };
    set((state) => pushPreviewState(state, payload));
  },
  previewBack: () => {
    const { previewHistory, previewHistoryIndex } = get();
    if (previewHistoryIndex <= 0) return;
    const nextIndex = previewHistoryIndex - 1;
    set({
      previewHistoryIndex: nextIndex,
      previewItem: previewHistory[nextIndex] ?? null,
    });
  },
  previewForward: () => {
    const { previewHistory, previewHistoryIndex } = get();
    if (previewHistoryIndex < 0 || previewHistoryIndex >= previewHistory.length - 1) return;
    const nextIndex = previewHistoryIndex + 1;
    set({
      previewHistoryIndex: nextIndex,
      previewItem: previewHistory[nextIndex] ?? null,
    });
  },
  setSidebarWidth: (width) => {
    const next = clampSidebarWidth(width, get().viewportWidth);
    if (next === get().sidebarWidth) return;
    storeWidth(widthStorage(), SIDEBAR_WIDTH_KEY, next);
    set({ sidebarWidth: next });
  },
  setTaskDrawerWidth: (width) => {
    const next = clampTaskDrawerWidth(width, get().viewportWidth, get().sidebarWidth);
    if (next === get().taskDrawerWidth) return;
    storeWidth(widthStorage(), TASK_DRAWER_WIDTH_KEY, next);
    set({ taskDrawerWidth: next });
  },
  setTaskDrawerWide: (wide) => set({ taskDrawerWide: wide }),
  setViewportWidth: (width) => {
    if (width === get().viewportWidth) return;
    set({ viewportWidth: width });
  },
  setShowActivityThinking: (visible) => {
    if (typeof window !== "undefined") {
      window.localStorage.setItem(SHOW_THINKING_KEY, visible ? "true" : "false");
    }
    set({ showActivityThinking: visible });
  },
  toggleTheme: () => {
    const theme = get().theme === "dark" ? "light" : "dark";
    applyTheme(theme);
    set({ theme });
  },

  selectProject: async (id) => {
    const project = id ? get().projects.find((item) => item.id === id) : null;
    const enabled = new Set(
      get().servers.filter((server) => server.enabled).map((server) => server.id),
    );
    const projectMcp = project?.mcpIds.filter((mcpId) => enabled.has(mcpId)) ?? [];
    set({
      ...composerStateForProject(get(), id),
      activeProjectId: id,
      projectSettingsId: null,
      activeSessionId: null,
      messages: [],
      draft: "",
      composerQuotes: [],
      sideQuestionComposer: null,
      attachments: [],
      loadingMessages: false,
      pendingSideQuestion: null,
      sessionMcp:
        projectMcp.length > 0
          ? projectMcp
          : id
            ? []
            : Array.from(enabled),
    });
    if (id) {
      await get().refreshProjectContext(id);
    }
    await get().refreshSlashCommands();
  },

  openProjectSettings: async (id) => {
    set({
      projectSettingsId: id,
      activeProjectId: id,
      // A real session owns the composer through `selectSession`; an empty
      // composer follows the project whose settings just became active.
      ...(get().activeSessionId ? {} : composerStateForProject(get(), id)),
    });
    await get().refreshProjectContext(id);
  },

  closeProjectSettings: () => {
    set({
      projectSettingsId: null,
      ...(get().activeSessionId
        ? {}
        : composerStateForProject(get(), get().activeProjectId)),
    });
  },

  toggleProjectsExpanded: () => set({ projectsExpanded: !get().projectsExpanded }),

  createProject: async (name, description = "") => {
    try {
      const project = await api.createProject({ name, description, mcpIds: [] });
      set({ projects: [...get().projects, project] });
      await get().selectProject(project.id);
    } catch (error) {
      toast.error(t("store.createProjectError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  updateProject: async (id, input) => {
    try {
      const updated = await api.updateProject(id, input);
      set({
        projects: get().projects.map((project) => (project.id === id ? updated : project)),
      });
      await get().refreshProjectContext(id);
    } catch (error) {
      toast.error(t("store.updateProjectError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  deleteProject: async (id) => {
    try {
      const wasActive = get().activeProjectId === id;
      await api.deleteProject(id);
      set({
        projects: get().projects.filter((project) => project.id !== id),
        sessions: get().sessions.map((session) =>
          session.projectId === id ? { ...session, projectId: null } : session,
        ),
        skills: get().skills.filter(
          (skill) => skill.scope !== "project" || skill.projectId !== id,
        ),
        projectSettingsId: get().projectSettingsId === id ? null : get().projectSettingsId,
        activeProjectId: get().activeProjectId === id ? null : get().activeProjectId,
        activeSessionId: get().activeProjectId === id ? null : get().activeSessionId,
        messages: get().activeProjectId === id ? [] : get().messages,
        maskingPolicies: Object.fromEntries(
          Object.entries(get().maskingPolicies).filter(([projectId]) => projectId !== id),
        ),
      });
      if (wasActive) {
        const enabled = new Set(
          get().servers.filter((server) => server.enabled).map((server) => server.id),
        );
        set({
          ...composerStateForProject(get(), null),
          projectSettingsId: null,
          activeSessionId: null,
          messages: [],
          draft: "",
          attachments: [],
          loadingMessages: false,
          pendingSideQuestion: null,
          sessionMcp: Array.from(enabled),
        });
        await get().refreshSlashCommands();
      }
    } catch (error) {
      toast.error(t("store.deleteProjectError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  addProjectFolder: async (id, path) => {
    try {
      const updated = await api.addProjectFolder(id, path);
      set({
        projects: get().projects.map((project) => (project.id === id ? updated : project)),
      });
      await get().refreshProjectContext(id);
    } catch (error) {
      toast.error(t("store.addProjectFolderError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  removeProjectFolder: async (id, path) => {
    try {
      const updated = await api.removeProjectFolder(id, path);
      set({
        projects: get().projects.map((project) => (project.id === id ? updated : project)),
      });
      await get().refreshProjectContext(id);
    } catch (error) {
      toast.error(t("store.removeProjectFolderError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  toggleProjectSkill: async (projectId, skillId, enabled) => {
    const project = get().projects.find((item) => item.id === projectId);
    if (!project) return false;
    const previous = project.enabledSkillIds;
    const next = enabled
      ? Array.from(new Set([...previous, skillId]))
      : previous.filter((id) => id !== skillId);
    set({
      projects: get().projects.map((item) =>
        item.id === projectId ? { ...item, enabledSkillIds: next } : item,
      ),
    });
    try {
      await api.toggleProjectSkill(projectId, skillId, enabled);
      await get().refreshProjectContext(projectId);
      await get().refreshSlashCommands();
      return true;
    } catch (error) {
      set({
        projects: get().projects.map((item) =>
          item.id === projectId ? { ...item, enabledSkillIds: previous } : item,
        ),
      });
      toast.error(t("store.toggleProjectSkillError"), {
        description: error instanceof Error ? error.message : String(error),
      });
      return false;
    }
  },

  forkProjectSkill: async (projectId, skillId) => {
    try {
      await api.forkSkillToProject(skillId, projectId);
      await get().refreshProjectContext(projectId);
      await get().refreshSlashCommands();
      toast.success(t("store.forkProjectSkillSuccess"));
    } catch (error) {
      toast.error(t("store.forkProjectSkillError"), {
        description: messageOf(error),
      });
      throw error;
    }
  },

  importProjectSkill: async (projectId, sourcePath, slug) => {
    try {
      const skill = await api.importSkillFile(
        { scope: "project", projectId },
        sourcePath,
        slug ?? null,
      );
      await get().refreshProjectContext(projectId);
      await get().refreshSlashCommands();
      toast.success(t("store.importProjectSkillSuccess", { name: skill.name }));
    } catch (error) {
      toast.error(t("store.importProjectSkillError"), {
        description: messageOf(error),
      });
      throw error;
    }
  },

  updateProjectSkill: async (projectId, input) => {
    try {
      const skill = await api.updateSkill(input);
      await get().refreshProjectContext(projectId);
      await get().refreshSlashCommands();
      toast.success(t("store.updateProjectSkillSuccess"));
      return skill;
    } catch (error) {
      toast.error(t("store.updateProjectSkillError"), {
        description: messageOf(error),
      });
      throw error;
    }
  },

  deleteProjectSkill: async (projectId, skillId) => {
    try {
      await api.deleteSkill(skillId);
      await get().refreshProjectContext(projectId);
      await get().refreshSlashCommands();
      toast.success(t("store.deleteProjectSkillSuccess"));
    } catch (error) {
      toast.error(t("store.deleteProjectSkillError"), {
        description: messageOf(error),
      });
      throw error;
    }
  },

  setProjectRuleFileEnabled: async (projectId, path, enabled) => {
    const project = get().projects.find((item) => item.id === projectId);
    if (!project) return;
    const previous = project.disabledRuleFiles;
    const disabledRuleFiles = enabled
      ? previous.filter((item) => item !== path)
      : previous.includes(path)
        ? previous
        : [...previous, path];
    set({
      projects: get().projects.map((item) =>
        item.id === projectId ? { ...item, disabledRuleFiles } : item,
      ),
    });
    try {
      await api.toggleProjectRuleFile(projectId, path, enabled);
      await get().refreshProjectContext(projectId);
    } catch (error) {
      set({
        projects: get().projects.map((item) =>
          item.id === projectId ? { ...item, disabledRuleFiles: previous } : item,
        ),
      });
      toast.error(t("store.toggleRuleFileError"), {
        description: messageOf(error),
      });
      throw error;
    }
  },

  setProjectInheritGlobalRules: async (projectId, inherit) => {
    const project = get().projects.find((item) => item.id === projectId);
    if (!project) return;
    const previous = project.inheritGlobalRules;
    set({
      projects: get().projects.map((item) =>
        item.id === projectId ? { ...item, inheritGlobalRules: inherit } : item,
      ),
    });
    try {
      await api.setProjectInheritGlobalRules(projectId, inherit);
      await get().refreshProjectContext(projectId);
    } catch (error) {
      set({
        projects: get().projects.map((item) =>
          item.id === projectId ? { ...item, inheritGlobalRules: previous } : item,
        ),
      });
      toast.error(t("store.toggleInheritRulesError"), {
        description: messageOf(error),
      });
      throw error;
    }
  },

  toggleGlobalSkill: async (skillId, enabled) => {
    try {
      // Global enablement is reloaded from `list_skills(None)` only after the
      // write succeeds; the returned list is the source of truth.
      await api.toggleGlobalSkill(skillId, enabled);
      await get().refreshGlobalSkills();
      await get().refreshSlashCommands();
      return true;
    } catch (error) {
      toast.error(t("store.toggleGlobalSkillError"), {
        description: error instanceof Error ? error.message : String(error),
      });
      return false;
    }
  },

  saveProjectProfile: async (projectId, input) => {
    // Profile fields use the extended `update_project` input, not a separate
    // command per field. Unlike the generic update path, failures are rethrown
    // so the profile form can keep the draft visible with the exact error.
    try {
      const updated = await api.updateProject(projectId, input);
      set({
        projects: get().projects.map((project) => (project.id === projectId ? updated : project)),
      });
      if (!get().activeSessionId && get().activeProjectId === projectId) {
        set(composerStateForProject(get(), projectId));
      }
      await get().refreshProjectContext(projectId);
      toast.success(t("store.saveProjectProfileSuccess"));
    } catch (error) {
      toast.error(t("store.saveProjectProfileError"), {
        description: messageOf(error),
      });
      throw error;
    }
  },

  moveSession: async (sessionId, projectId) => {
    const session = get().sessions.find((item) => item.id === sessionId);
    if (!session) return;
    const previousProject = session.projectId;
    try {
      await api.moveSessionToProject(sessionId, projectId);
      set({
        sessions: get().sessions.map((item) =>
          item.id === sessionId ? { ...item, projectId } : item,
        ),
        activeProjectId:
          get().activeSessionId === sessionId ? projectId : get().activeProjectId,
        projects: get().projects.map((project) => {
          let count = project.chatCount;
          if (project.id === previousProject) count -= 1;
          if (project.id === projectId) count += 1;
          return count === project.chatCount ? project : { ...project, chatCount: Math.max(0, count) };
        }),
      });
      if (projectId) await get().refreshProjectContext(projectId);
    } catch (error) {
      toast.error(t("store.moveSessionError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  refreshProjectContext: async (projectId) => {
    try {
      const [breakdown, projectSkills] = await Promise.all([
        api.getProjectCustomizations(projectId),
        api.listSkills(projectId),
      ]);
      // A project list also contains global entries with project-enablement
      // flags. Global rows must keep their global `enabled` value, so only the
      // project/repo rows from this response are merged in.
      const global = get().skills.filter((skill) => skill.scope === "global");
      // Only this project's project/repo rows are replaced. Another project's
      // repo rows stay cached until that project itself is refreshed.
      const otherScopes = get().skills.filter(
        (skill) =>
          skill.scope !== "global" &&
          !(
            (skill.scope === "project" || skill.scope === "repo") &&
            skill.projectId === projectId
          ),
      );
      // This project's list is authoritative for enablement across every
      // scope; the project row must not be patched locally by each mutation.
      const enabledSkillIds = Array.from(
        new Set(projectSkills.filter((skill) => skill.enabled).map((skill) => skill.id)),
      );
      set({
        projectContexts: { ...get().projectContexts, [projectId]: breakdown },
        projects: get().projects.map((project) =>
          project.id === projectId ? { ...project, enabledSkillIds } : project,
        ),
        skills: [
          ...global,
          ...otherScopes,
          ...projectSkills.filter((skill) => skill.scope !== "global"),
        ],
      });
      if (!get().activeSessionId) void get().refreshContextPreview();
    } catch (error) {
      toast.error(t("store.refreshProjectContextError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  refreshMaskingPolicy: async (projectId) => {
    try {
      const policy = await api.getMaskingPolicy(projectId);
      set({
        maskingPolicies: { ...get().maskingPolicies, [projectId]: policy },
      });
    } catch (error) {
      toast.error(t("store.refreshMaskingError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  setProjectMasking: async (projectId, policy) => {
    const previous = get().maskingPolicies[projectId];
    // Optimistic, like the other switches: the UI must react at once and roll
    // back if the backend refuses the write.
    set({
      maskingPolicies: { ...get().maskingPolicies, [projectId]: policy },
    });
    try {
      const saved = await api.setMaskingPolicy(projectId, policy);
      set({
        maskingPolicies: { ...get().maskingPolicies, [projectId]: saved },
      });
      toast.success(t("store.saveMaskingSuccess"));
    } catch (error) {
      const rolledBack = { ...get().maskingPolicies };
      if (previous) rolledBack[projectId] = previous;
      else delete rolledBack[projectId];
      set({ maskingPolicies: rolledBack });
      toast.error(t("store.saveMaskingError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  refreshGlobalMaskingPolicy: async () => {
    try {
      const policy = await api.getMaskingPolicy(null);
      set({ globalMaskingPolicy: policy });
    } catch {
      // Settings panel surfaces explicit errors when opened.
    }
  },

  setGlobalMaskingPolicy: (policy) => {
    // Drop cached project policies so projects without an override pick up the new global default.
    set({ globalMaskingPolicy: policy, maskingPolicies: {} });
  },

  refreshSessionVault: async (sessionId) => {
    try {
      const entries = await api.getSessionVault(sessionId);
      set((state) => ({
        sessionVaults: { ...state.sessionVaults, [sessionId]: entries },
      }));
    } catch {
      // Non-critical on switch; chat renders without unmasking if backend errors.
    }
  },

  addVaultTerm: async (sessionId, original, category) => {
    const trimmed = original.trim();
    if (!trimmed) return;
    try {
      const entries = await api.addVaultTerm(sessionId, trimmed, category);
      set((state) => ({
        sessionVaults: { ...state.sessionVaults, [sessionId]: entries },
      }));
    } catch (error) {
      toast.error(t("dlp.vault.addError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  removeVaultEntry: async (sessionId, token) => {
    try {
      const entries = await api.removeVaultEntry(sessionId, token);
      set((state) => ({
        sessionVaults: { ...state.sessionVaults, [sessionId]: entries },
      }));
    } catch (error) {
      toast.error(t("dlp.vault.removeError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  clearSessionVault: async (sessionId) => {
    try {
      const entries = await api.clearSessionVault(sessionId);
      set((state) => ({
        sessionVaults: { ...state.sessionVaults, [sessionId]: entries },
      }));
    } catch (error) {
      toast.error(t("dlp.vault.clearError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  toggleShowCloudView: () => {
    set((state) => ({ showCloudView: !state.showCloudView }));
  },

  refreshSmartDlpStatus: async () => {
    try {
      const status = await api.getSmartDlpStatus();
      set({ smartDlpStatus: status });
    } catch {
      // Non-critical at startup.
    }
  },

  refreshSlashCommands: async () => {
    try {
      const commands = await api.listSlashCommands(get().activeProjectId);
      set({ slashCommands: commands });
    } catch {
      // The command list is not critical for chat: the composer simply hides the popover.
    }
  },

  refreshGlobalSkills: async () => {
    try {
      // `None` is the only authoritative view of global enablement; the
      // bootstrap list merges projects and reports these rows disabled.
      const global = await api.listSkills(undefined);
      set({
        skills: [
          ...global,
          ...get().skills.filter((skill) => skill.scope !== "global"),
        ],
      });
      // Outside a chat the composer preview is the only visible context
      // estimate, so a global toggle must refresh it immediately.
      if (!get().activeSessionId) void get().refreshContextPreview();
    } catch {
      // Skills are optional; a transient read failure must not break chat.
    }
  },

  refreshSkills: async () => {
    await get().refreshGlobalSkills();
    const projectId = get().activeProjectId;
    if (projectId) await get().refreshProjectContext(projectId);
  },

  setGlobalRules: async (markdown) => {
    try {
      await api.setGlobalRules(markdown);
      set({ globalRules: markdown });
      // Cached project breakdown and draft preview were built with the old
      // global rules: reload both, like the project rules save path.
      const projectId = get().activeProjectId;
      if (projectId) await get().refreshProjectContext(projectId);
      await get().refreshContextPreview();
      toast.success(t("store.saveGlobalRulesSuccess"));
    } catch (error) {
      toast.error(t("store.saveGlobalRulesError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  applyLearningProposal: async (sessionId, messageId, proposalJson) => {
    try {
      const report = await api.applyLearningProposal(sessionId, messageId, proposalJson);
      set({
        appliedProposals: { ...get().appliedProposals, [messageId]: report },
      });
      const data = await api.getBootstrap();
      set({
        globalRules: data.globalRulesMarkdown,
        projects: data.projects,
        skills: data.skills,
        appliedProposals: data.appliedProposals,
      });
      await get().refreshPrompts(get().activeProjectId);
      await get().refreshSlashCommands();
      if (get().activeProjectId) {
        await get().refreshProjectContext(get().activeProjectId!);
      }
      void get().refreshContextPreview();
      const targetLabel = t(
        pluralKey(report.applied, {
          one: "store.applyLearningTarget.one",
          few: "store.applyLearningTarget.few",
          many: "store.applyLearningTarget.many",
        }),
      );
      toast.success(t("store.applyLearningSuccess"), {
        description: t("store.applyLearningDescription", {
          count: report.applied,
          target: targetLabel,
        }),
      });
      return report;
    } catch (error) {
      toast.error(t("store.applyLearningError"), {
        description: error instanceof Error ? error.message : String(error),
      });
      throw error;
    }
  },

  refreshPrompts: async (projectId = null) => {
    try {
      set({ prompts: await api.listPrompts(projectId) });
    } catch {
      // Prompts are optional for chat; the slash list has its own refresh.
    }
  },

  createPrompt: async (input) => {
    try {
      const prompt = await api.createPrompt(input);
      await get().refreshPrompts(prompt.projectId ?? null);
      void get().refreshSlashCommands();
      toast.success(t("store.createPromptSuccess"));
    } catch (error) {
      // The prompt form needs the exact backend message inline, so the error
      // is rethrown after the toast for other callers.
      toast.error(t("store.createPromptError"), {
        description: error instanceof Error ? error.message : String(error),
      });
      throw error;
    }
  },

  updatePrompt: async (input) => {
    try {
      const prompt = await api.updatePrompt(input);
      await get().refreshPrompts(prompt.projectId ?? null);
      void get().refreshSlashCommands();
      toast.success(t("store.updatePromptSuccess"));
    } catch (error) {
      toast.error(t("store.updatePromptError"), {
        description: error instanceof Error ? error.message : String(error),
      });
      throw error;
    }
  },

  deletePrompt: async (promptId) => {
    const prompt = get().prompts.find((item) => item.id === promptId);
    try {
      await api.deletePrompt(promptId);
      await get().refreshPrompts(prompt?.projectId ?? null);
      void get().refreshSlashCommands();
      toast.success(t("store.deletePromptSuccess"));
    } catch (error) {
      toast.error(t("store.deletePromptError"), {
        description: error instanceof Error ? error.message : String(error),
      });
      throw error;
    }
  },

  setGoal: async (goal) => {
    const session = await ensureSession(get, set);
    if (!session) return;
    try {
      const updated = await api.setSessionGoal(session.id, goal);
      set({
        sessions: get().sessions.map((item) => (item.id === updated.id ? updated : item)),
        draft: "",
      });
      toast.success(goal ? t("store.goalPinned") : t("store.goalCleared"), {
        description: goal ?? undefined,
      });
    } catch (error) {
      toast.error(t("store.saveGoalError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  askSideQuestion: async (question) => {
    const session = await ensureSession(get, set);
    if (!session) return;
    set({ pendingSideQuestion: { sessionId: session.id, question } });
    try {
      const side = await api.runSideQuestion(session.id, question);
      set({
        sideQuestions: {
          ...get().sideQuestions,
          [session.id]: [...(get().sideQuestions[session.id] ?? []), side],
        },
        pendingSideQuestion: null,
      });
    } catch (error) {
      set({ pendingSideQuestion: null });
      toast.error(t("store.sideQuestionError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  askOracle: async (question) => {
    const session = await ensureSession(get, set);
    if (!session) return;
    set({ pendingSideQuestion: { sessionId: session.id, question: `[Oracle] ${question}` } });
    try {
      const side = await api.runOracleQuestion(session.id, question);
      set({
        sideQuestions: {
          ...get().sideQuestions,
          [session.id]: [...(get().sideQuestions[session.id] ?? []), side],
        },
        pendingSideQuestion: null,
      });
    } catch (error) {
      set({ pendingSideQuestion: null });
      toast.error(t("store.oracleError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  startPlanTurn: async (task) => {
    const session = await ensureSession(get, set);
    if (!session || get().isSessionBusy(session.id)) return;
    const prevMode = get().executionMode;
    if (prevMode !== "readonly") {
      set((state) => ({
        planReturnModeBySession: {
          ...state.planReturnModeBySession,
          [session.id]: prevMode,
        },
      }));
      await get().setExecutionMode("readonly");
    }
    const prompt = [
      `Task to plan (read-only research first — do NOT edit files yet): ${task}`,
      "",
      "Inspect the codebase using read/grep/find/ls/explore, then present an actionable step-by-step plan inside a single fenced block with info string `plan-proposal` (use four backticks ````plan-proposal if the plan contains inner code blocks):",
      "````plan-proposal",
      "### Goal",
      "...",
      "### Steps",
      "1. ...",
      "### Verification",
      "- ...",
      "````",
    ].join("\n");
    await get().send(prompt);
  },

  approvePlan: async (sessionId, messageId, editedPlan) => {
    const trimmed = editedPlan.trim();
    if (!trimmed || get().isSessionBusy(sessionId)) return;
    set((state) => ({
      approvedPlans: { ...state.approvedPlans, [messageId]: true },
    }));
    if (get().activeSessionId !== sessionId) {
      await get().selectSession(sessionId);
    }
    if (get().executionMode === "readonly") {
      const returnMode = get().planReturnModeBySession[sessionId] ?? "smart";
      await get().setExecutionMode(returnMode);
    }
    await get().send(`Execute the approved plan below:\n\n${trimmed}`);
  },

  revisePlan: async (sessionId, feedback) => {
    const trimmed = feedback.trim();
    if (!trimmed || get().isSessionBusy(sessionId)) return;
    if (get().activeSessionId !== sessionId) {
      await get().selectSession(sessionId);
    }
    if (get().executionMode !== "readonly") {
      await get().setExecutionMode("readonly");
    }
    await get().send(
      `Revise the plan based on this feedback and output an updated \`\`\`plan-proposal\`\`\` block:\n\n${trimmed}`,
    );
  },

  saveModelConnection: async (input) => {
    try {
      const saved = await api.upsertModelConnection(input);
      const exists = get().modelConnections.some((item) => item.id === saved.id);
      const activeForSaved =
        get().activeConnectionId === saved.id || !get().activeConnectionId;
      const activeModel =
        activeForSaved && saved.models.includes(get().activeModelId)
          ? get().activeModelId
          : (saved.defaultModelId ?? saved.models[0] ?? "");
      const defaultForSaved =
        get().defaultConnectionId === saved.id || !get().defaultConnectionId;
      const defaultModel =
        defaultForSaved && saved.models.includes(get().defaultModelId)
          ? get().defaultModelId
          : (saved.defaultModelId ?? saved.models[0] ?? "");
      set({
        modelConnections: exists
          ? get().modelConnections.map((item) => (item.id === saved.id ? saved : item))
          : [...get().modelConnections, saved],
        activeConnectionId: activeForSaved ? saved.id : get().activeConnectionId,
        activeModelId: activeForSaved ? activeModel : get().activeModelId,
        defaultConnectionId: defaultForSaved ? saved.id : get().defaultConnectionId,
        defaultModelId: defaultForSaved ? defaultModel : get().defaultModelId,
      });
      if (!get().activeSessionId) void get().refreshContextPreview();
      void get().refreshPi();
      toast.success(exists ? t("store.connectionUpdated") : t("store.connectionAdded"));
      return saved;
    } catch (error) {
      toast.error(t("store.saveConnectionError"), {
        description: error instanceof Error ? error.message : String(error),
      });
      return null;
    }
  },

  discoverProviderModels: async (connectionId) => {
    try {
      const models = await api.discoverProviderModels(connectionId);
      const data = await api.getBootstrap();
      set({ modelConnections: data.modelConnections, pi: data.pi });
      toast.success(t("store.modelsDiscovered", { count: models.length }));
      return models;
    } catch (error) {
      toast.error(t("store.discoverModelsError"), {
        description: error instanceof Error ? error.message : String(error),
      });
      return [];
    }
  },

  deleteModelConnection: async (id) => {
    try {
      await api.deleteModelConnection(id);
      const remaining = get().modelConnections.filter((item) => item.id !== id);
      const next = remaining[0];
      set({
        modelConnections: remaining,
        activeConnectionId:
          get().activeConnectionId === id ? (next?.id ?? "") : get().activeConnectionId,
        activeModelId:
          get().activeConnectionId === id
            ? (next?.defaultModelId ?? next?.models[0] ?? "")
            : get().activeModelId,
        defaultConnectionId:
          get().defaultConnectionId === id ? (next?.id ?? "") : get().defaultConnectionId,
        defaultModelId:
          get().defaultConnectionId === id
            ? (next?.defaultModelId ?? next?.models[0] ?? "")
            : get().defaultModelId,
      });
      void get().refreshPi();
      toast.success(t("store.deleteConnectionSuccess"));
    } catch (error) {
      toast.error(t("store.deleteConnectionError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  fetchRemoteModels: (baseUrl, apiKey, protocol, connectionId) =>
    api.fetchRemoteModels(baseUrl, apiKey, protocol, connectionId),

  setBtwModel: async (id) => {
    try {
      await api.setBtwModel(id);
      set({ btwModelId: id });
      toast.success(t("store.btwModelUpdated"));
    } catch (error) {
      toast.error(t("store.btwModelError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  setFastModel: async (spec) => {
    try {
      await api.setFastModel(spec);
      set({ fastModelSpec: spec });
      toast.success(t("store.fastModelUpdated"));
    } catch (error) {
      toast.error(t("store.fastModelError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  setOracleModel: async (spec) => {
    try {
      await api.setOracleModel(spec);
      set({ oracleModelSpec: spec });
      toast.success(t("store.oracleModelUpdated"));
    } catch (error) {
      toast.error(t("store.oracleModelError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  setDefaultModel: async (connectionId, modelId) => {
    try {
      await api.setDefaultModel(connectionId, modelId);
      set({
        defaultConnectionId: connectionId,
        defaultModelId: modelId,
        ...(get().activeSessionId
          ? {}
          : { activeConnectionId: connectionId, activeModelId: modelId }),
      });
      void get().refreshPi();
      toast.success(t("store.defaultModelUpdated"));
    } catch (error) {
      toast.error(t("store.defaultModelError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  setTruncation: async (head, tail) => {
    try {
      await api.setTruncation(head, tail);
      set({ truncateHeadLines: head, truncateTailLines: tail });
      toast.success(t("store.truncationUpdated"));
    } catch (error) {
      toast.error(t("store.truncationError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  setWarmSpare: async (enabled) => {
    const previous = get().warmSpare;
    // Optimistic, like `setTruncation`: the switch must react at once and roll
    // back if the backend refuses the write.
    set({ warmSpare: enabled });
    try {
      const saved = await api.setWarmSpare(enabled);
      set({ warmSpare: saved });
      toast.success(saved ? t("store.warmSpareEnabled") : t("store.warmSpareDisabled"));
    } catch (error) {
      set({ warmSpare: previous });
      toast.error(t("store.warmSpareError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  setUiScale: async (scale) => {
    // Local validation keeps malformed hotkey math away from the backend and
    // makes the refusal visible through the return value. The stored value is
    // only replaced with what the backend persisted (it quantizes).
    if (!isUiScale(scale)) return false;
    try {
      const saved = await api.setUiScale(scale);
      set({ uiScale: saved });
      return true;
    } catch (error) {
      toast.error(t("store.uiScaleError"), {
        description: error instanceof Error ? error.message : String(error),
      });
      return false;
    }
  },

  setUiLocale: async (locale) => {
    if (!isLocale(locale)) return false;
    try {
      const saved = await api.setUiLocale(locale);
      setLocale(saved);
      set({ uiLocale: saved });
      return true;
    } catch (error) {
      toast.error(t("store.uiLocaleError"), {
        description: error instanceof Error ? error.message : String(error),
      });
      return false;
    }
  },

  sessionStatus: (id) => statusOf(get().runStates, id),

  // Liveness, not display status: a mid-turn `error` keeps the turn busy, and a
  // pending approval blocks the chat even before the first delta arrives.
  isSessionBusy: (id) => runBusy(get().runStates[id]),

  bufferedText: (id) => get().runStates[id]?.text ?? "",

  // A pending approval is always the user's to answer, whatever the status says.
  currentApproval: (id) => get().runStates[id]?.approvals[0] ?? null,

  refreshSessionHistory: async (id, keepMessageId) => {
    try {
      const [sessionMessages, side, stats] = await Promise.all([
        api.getMessages(id),
        api.listSideQuestions(id).catch(() => []),
        api.getSessionContextStats(id).catch(() => null),
      ]);
      const messages = sessionMessages.messages;
      const current = get();
      const known = new Set(messages.map((item) => item.id));
      // A `send` that raced this read owns messages SQLite has not seen yet:
      // keep them instead of letting the stale list blank the answer. A turn
      // that just ended keeps its final row by id even if the write lags.
      const live = (current.messagesBySession[id] ?? []).filter(
        (item) =>
          !known.has(item.id) &&
          (item.status === "streaming" ||
            item.id.startsWith("local-") ||
            item.id === keepMessageId),
      );
      set({
        ...withTranscript(current, id, live.length > 0 ? [...messages, ...live] : messages),
        ...(current.activeSessionId === id ? { loadingMessages: false } : {}),
        appliedProposals: {
          ...current.appliedProposals,
          ...sessionMessages.appliedProposals,
        },
        sideQuestions: { ...current.sideQuestions, [id]: side },
        ...(stats ? { contextStats: { ...current.contextStats, [id]: stats } } : {}),
      });
    } catch (error) {
      if (get().activeSessionId === id) set({ loadingMessages: false });
      toast.error(t("store.loadHistoryError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  send: async (explicitText) => {
    const explicit = explicitText?.trim() ?? "";
    const baseText = explicit || get().draft.trim();
    const quotes = explicit ? [] : get().composerQuotes;
    const attachments = explicit ? [] : get().attachments;
    if (!baseText && quotes.length === 0 && attachments.length === 0) return;

    if (!explicit && baseText) {
      // Harness-level commands are intercepted before any messages are created.
      const goalArg = slashArgument(baseText, "goal");
      if (goalArg !== null) {
        if (!goalArg) {
          const current = get().sessions.find((item) => item.id === get().activeSessionId)?.goal;
          toast.message(current ? t("store.currentGoal") : t("store.noGoalYet"), {
            description: current ?? t("store.goalUsageHint"),
          });
          return;
        }
        await get().setGoal(goalArg);
        return;
      }
      const btwArg = slashArgument(baseText, "btw");
      if (btwArg !== null) {
        if (!btwArg) {
          toast.message(t("store.btwPromptTitle"), {
            description: t("store.btwPromptDescription"),
          });
          return;
        }
        set({ draft: "" });
        await get().askSideQuestion(btwArg);
        return;
      }
      const handoffArg = slashArgument(baseText, "handoff");
      if (handoffArg !== null) {
        set({ draft: "" });
        await get().handoffSession(handoffArg || undefined);
        return;
      }
      const oracleArg = slashArgument(baseText, "oracle");
      if (oracleArg !== null) {
        if (!oracleArg) {
          toast.message(t("store.oraclePromptTitle"), {
            description: t("store.oraclePromptDescription"),
          });
          return;
        }
        set({ draft: "" });
        await get().askOracle(oracleArg);
        return;
      }
      const planArg = slashArgument(baseText, "plan");
      if (planArg !== null) {
        if (!planArg) {
          toast.message(t("store.planPromptTitle"), {
            description: t("store.planPromptDescription"),
          });
          return;
        }
        set({ draft: "" });
        await get().startPlanTurn(planArg);
        return;
      }
      const worktreeArg = slashArgument(baseText, "worktree");
      if (worktreeArg !== null) {
        set({ draft: "" });
        await get().createWorktree(worktreeArg || undefined);
        return;
      }
    }

    const text =
      quotes.length > 0
        ? composeWithQuotes(
            quotes.map((item) => item.text),
            baseText,
          )
        : baseText;

    const session = await ensureSession(get, set);
    if (!session) return;
    const sessionId = session.id;
    // The gate is scoped to this chat: another session streaming in the
    // background must not stop the user from sending here.
    if (get().isSessionBusy(sessionId)) return;

    const now = new Date().toISOString();
    const localUser: ChatMessage = {
      id: `local-user-${Date.now()}`,
      sessionId,
      role: "user",
      content: text,
      thinking: null,
      toolCalls: [],
      timeline: [],
      steps: [],
      attachments,
      createdAt: now,
      status: "done",
    };
    const placeholder: ChatMessage = {
      id: `local-assistant-${Date.now()}`,
      sessionId,
      role: "assistant",
      content: "",
      thinking: "",
      toolCalls: [],
      timeline: [],
      steps: [],
      attachments: [],
      createdAt: now,
      status: "streaming",
    };

    const runStates: Runs = {
      ...get().runStates,
      [sessionId]: {
        ...emptyRun(),
        status: "streaming",
        active: true,
        streamingMessageId: placeholder.id,
      },
    };
    const beforeSend = get();
    set({
      ...withTranscript(beforeSend, sessionId, [
        ...transcriptOf(beforeSend, sessionId),
        localUser,
        placeholder,
      ]),
      draft: explicit ? get().draft : "",
      composerQuotes: explicit ? get().composerQuotes : [],
      attachments: explicit ? get().attachments : [],
      runStates,
    });

    try {
      const result = await api.sendPrompt(sessionId, text, attachments);
      const current = get();
      const messages = transcriptOf(current, sessionId).map((message) => {
        if (message.id === localUser.id) return result.userMessage;
        if (message.id === placeholder.id) return { ...message, id: result.assistantMessageId };
        return message;
      });
      const run = current.runStates[sessionId];
      const withMessageId: Runs =
        run && run.active
          ? {
              ...current.runStates,
              [sessionId]: { ...run, streamingMessageId: result.assistantMessageId },
            }
          : current.runStates;
      set({
        ...withTranscript(current, sessionId, messages),
        sessions: current.sessions.map((item) => (item.id === result.session.id ? result.session : item)),
        runStates: withMessageId,
      });
      void get().refreshContextStats(sessionId);
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      const current = get();
      const runStates: Runs = {
        ...current.runStates,
        [sessionId]: { ...emptyRun(), status: "error", lastError: message },
      };
      set({
        ...withTranscript(
          current,
          sessionId,
          transcriptOf(current, sessionId).map((item) =>
            item.id === placeholder.id
              ? { ...item, content: message, error: message, status: "error" }
              : item,
          ),
        ),
        runStates,
      });
      toast.error(t("store.sendPromptError"), { description: message });
    }
  },

  cancel: async () => {
    const sessionId = get().activeSessionId;
    if (!sessionId || !get().isSessionBusy(sessionId)) return;
    try {
      await api.cancelGeneration(sessionId);
      // `PiBridge::cancel` already cancelled every pending `ctx.ui.confirm`
      // dialog before aborting the turn, so clear liveness and approvals here
      // too — otherwise a dead approval banner stays on screen and blocks the
      // composer until the closing event arrives.
      const run = get().runStates[sessionId];
      if (run && (run.active || run.approvals.length > 0)) {
        set({
          runStates: {
            ...get().runStates,
            [sessionId]: {
              ...run,
              active: false,
              status: "idle",
              approvals: [],
              turnStatus: undefined,
            },
          },
        });
      }
      toast.message(t("store.cancelingResponse"));
    } catch (error) {
      toast.error(t("store.cancelError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  approveTool: async (sessionId, approvalId, approved, rememberScope = false) => {
    const run = get().runStates[sessionId];
    const approval = run ? approvalFor(get().runStates, sessionId, approvalId) : undefined;
    if (!run || !approval) return;
    const index = run.approvals.findIndex((item) => item.approvalId === approvalId);
    const scopeToRemember = approved && rememberScope && approval.scope ? approval.scope : null;
    // Optimistic and strictly one session: only this approval (plus queued
    // approvals of the same session scope when "Allow for session" was clicked)
    // leaves this run.
    const approvals = run.approvals.filter(
      (item) =>
        item.approvalId !== approvalId &&
        (!scopeToRemember || item.scope !== scopeToRemember),
    );
    const status: SessionStatus =
      approvals.length > 0
        ? "waiting-approval"
        : run.active
          ? "streaming"
          : run.status === "error"
            ? "error"
            : "idle";
    set({
      runStates: {
        ...get().runStates,
        [sessionId]: { ...run, status, approvals },
      },
    });
    try {
      if (scopeToRemember) {
        await api.respondToolApproval(sessionId, approvalId, approved, true);
      } else {
        await api.respondToolApproval(sessionId, approvalId, approved);
      }
    } catch (error) {
      // The decision never reached pi: put the approval back where it was so
      // the user can answer it again instead of losing the turn silently. Only a
      // run that is still live can be re-armed: a `done` (or cancel) that landed
      // while the answer was in flight already settled the turn, and restoring a
      // "waiting-approval" status there would resurrect a dead run and re-lock
      // the composer for a turn that no longer exists.
      const latest = get().runStates[sessionId];
      if (latest?.active) {
        const restored = [...latest.approvals];
        if (!restored.some((item) => item.approvalId === approvalId)) {
          restored.splice(Math.min(Math.max(index, 0), restored.length), 0, approval);
        }
        set({
          runStates: {
            ...get().runStates,
            [sessionId]: {
              ...latest,
              status: "waiting-approval",
              approvals: restored,
            },
          },
        });
      }
      toast.error(t("store.approveToolError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  togglePin: async (id) => {
    const session = get().sessions.find((item) => item.id === id);
    if (!session) return;
    const pinned = !session.pinned;
    set({
      sessions: get().sessions.map((item) => (item.id === id ? { ...item, pinned } : item)),
    });
    try {
      await api.togglePin(id, pinned);
    } catch (error) {
      set({
        sessions: get().sessions.map((item) => (item.id === id ? { ...item, pinned: !pinned } : item)),
      });
      toast.error(t("store.togglePinError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  renameSession: async (id, title) => {
    const name = title.trim();
    if (!name) return false;
    // Optimistic: the row renames immediately, and a refusal restores the
    // server's truth from `previous` instead of leaving a fake title on screen.
    const previous = get().sessions.find((item) => item.id === id)?.title ?? "";
    set({
      sessions: get().sessions.map((item) => (item.id === id ? { ...item, title: name } : item)),
    });
    try {
      await api.renameSession(id, name);
      return true;
    } catch (error) {
      set({
        sessions: get().sessions.map((item) =>
          item.id === id ? { ...item, title: previous } : item,
        ),
      });
      toast.error(t("store.renameSessionError"), {
        description: error instanceof Error ? error.message : String(error),
      });
      return false;
    }
  },

  newChatInProject: async (projectId) => {
    // The `+` on a project row opens a chat in that project: same reset as
    // `newChat`, with the project (and its MCP set) selected first.
    if (!get().projects.some((project) => project.id === projectId)) return;
    await get().selectProject(projectId);
  },

  renameProject: async (projectId, name) => {
    const trimmed = name.trim();
    if (!trimmed) return false;
    try {
      const updated = await api.updateProject(projectId, { name: trimmed });
      set({
        projects: get().projects.map((project) =>
          project.id === projectId ? updated : project,
        ),
      });
      return true;
    } catch (error) {
      toast.error(t("store.renameProjectError"), {
        description: error instanceof Error ? error.message : String(error),
      });
      return false;
    }
  },

  removeSession: async (id) => {
    try {
      const removed = get().sessions.find((item) => item.id === id);
      await api.deleteSession(id);
      const state = get();
      const previewHistory = state.previewHistory.filter((item) => item.sessionId !== id);
      const previewOwned = state.previewItem?.sessionId === id;
      set({
        sessions: state.sessions.filter((item) => item.id !== id),
        runStates: omitKey(state.runStates, id),
        messagesBySession: omitKey(state.messagesBySession, id),
        tasksBySession: omitKey(state.tasksBySession, id),
        bgTasksBySession: omitKey(state.bgTasksBySession, id),
        sessionVaults: omitKey(state.sessionVaults, id),
        checkpointsBySession: omitKey(state.checkpointsBySession, id),
        contextStats: omitKey(state.contextStats, id),
        sideQuestions: omitKey(state.sideQuestions, id),
        ...(previewOwned
          ? {
              previewDrawerOpen: false,
              previewItem: null,
              previewHistory,
              previewHistoryIndex: previewHistory.length - 1,
            }
          : previewHistory.length !== state.previewHistory.length
            ? {
                previewHistory,
                previewHistoryIndex: Math.min(state.previewHistoryIndex, previewHistory.length - 1),
              }
            : {}),
        projects: removed?.projectId
          ? state.projects.map((project) =>
              project.id === removed.projectId
                ? { ...project, chatCount: Math.max(0, project.chatCount - 1) }
                : project,
            )
          : state.projects,
      });
      if (get().activeSessionId === id) get().newChat();
      toast.success(t("store.deleteSessionSuccess"));
    } catch (error) {
      toast.error(t("store.deleteSessionError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  toggleServer: async (id) => {
    const server = get().servers.find((item) => item.id === id);
    if (!server) return;
    const enabled = !server.enabled;
    set({
      servers: get().servers.map((item) => (item.id === id ? { ...item, enabled } : item)),
    });
    try {
      await api.setMcpEnabled(id, enabled);
      if (!enabled && get().sessionMcp.includes(id)) {
        const next = get().sessionMcp.filter((item) => item !== id);
        set({ sessionMcp: next });
        const sessionId = get().activeSessionId;
        if (sessionId) {
          await api.setSessionMcp(sessionId, next);
          set({
            sessions: get().sessions.map((item) =>
              item.id === sessionId ? { ...item, mcpIds: next } : item,
            ),
          });
        }
      }
    } catch (error) {
      set({
        servers: get().servers.map((item) => (item.id === id ? { ...item, enabled: !enabled } : item)),
      });
      toast.error(t("store.toggleServerError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  toggleSessionMcp: async (id) => {
    const server = get().servers.find((item) => item.id === id);
    if (!server) return;
    if (!server.enabled) {
      get().openPanel("mcp");
      return;
    }
    const previous = get().sessionMcp;
    const has = previous.includes(id);
    const next = has ? previous.filter((item) => item !== id) : [...previous, id];
    set({ sessionMcp: next });
    const sessionId = get().activeSessionId;
    if (!sessionId) {
      void get().refreshContextPreview();
      return;
    }
    set({
      sessions: get().sessions.map((item) =>
        item.id === sessionId ? { ...item, mcpIds: next } : item,
      ),
    });
    try {
      await api.setSessionMcp(sessionId, next);
    } catch (error) {
      set({ sessionMcp: previous, sessions: get().sessions.map((item) => (item.id === sessionId ? { ...item, mcpIds: previous } : item)) });
      toast.error(t("store.toggleSessionMcpError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  checkHealth: async (id) => {
    set({
      servers: get().servers.map((item) => (item.id === id ? { ...item, status: "checking" } : item)),
    });
    try {
      const updated = await api.healthcheck(id);
      set({ servers: get().servers.map((item) => (item.id === id ? updated : item)) });
      if (updated.status === "online") {
        toast.success(t("store.healthcheckOnline", { name: updated.name }), {
          description: updated.statusDetail ?? undefined,
        });
      } else {
        toast.warning(t("store.healthcheckOffline", { name: updated.name }), {
          description: updated.statusDetail ?? undefined,
        });
      }
    } catch (error) {
      set({
        servers: get().servers.map((item) =>
          item.id === id
            ? { ...item, status: "offline", statusDetail: t("store.healthcheckFailedDetail") }
            : item,
        ),
      });
      toast.error(t("store.healthcheckError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  saveMcpServer: async (input) => {
    try {
      const saved = await api.upsertMcpServer(input);
      const exists = get().servers.some((item) => item.id === saved.id);
      set({
        servers: exists
          ? get().servers.map((item) => (item.id === saved.id ? saved : item))
          : [...get().servers, saved],
      });
      toast.success(exists ? t("store.mcpServerUpdated") : t("store.mcpServerAdded"));
    } catch (error) {
      toast.error(t("store.saveMcpServerError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  importMcpJson: async (json) => {
    try {
      const imported = await api.importMcpJson(json);
      const current = get().servers;
      const byId = new Map(imported.map((server) => [server.id, server]));
      const currentIds = new Set(current.map((server) => server.id));
      const servers = current.map((server) => byId.get(server.id) ?? server);
      for (const server of imported) {
        if (!currentIds.has(server.id)) servers.push(server);
      }
      set({ servers });
      if (imported.length > 0) {
        toast.success(t("store.importMcpSuccess", { count: imported.length }));
      }
      return imported;
    } catch (error) {
      // The dialog needs the exact backend message, so the error is rethrown
      // after the toast for other callers.
      toast.error(t("store.importMcpError"), {
        description: error instanceof Error ? error.message : String(error),
      });
      throw error;
    }
  },

  removeMcpServer: async (id) => {
    try {
      await api.deleteMcpServer(id);
      set({
        servers: get().servers.filter((item) => item.id !== id),
        sessionMcp: get().sessionMcp.filter((item) => item !== id),
      });
      toast.success(t("store.deleteMcpServerSuccess"));
    } catch (error) {
      toast.error(t("store.deleteMcpServerError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  toggleBuiltinTool: async (id, enabled) => {
    const previous = get().builtinTools;
    set({
      builtinTools: previous.map((tool) => (tool.id === id ? { ...tool, enabled } : tool)),
    });
    try {
      await api.setBuiltinToolEnabled(id, enabled);
    } catch (error) {
      set({ builtinTools: previous });
      toast.error(t("store.toggleBuiltinToolError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  setModel: async (connectionId, modelId) => {
    const sessionId = get().activeSessionId;
    const previousConnection = get().activeConnectionId;
    const previousModel = get().activeModelId;
    set({ activeConnectionId: connectionId, activeModelId: modelId });
    try {
      if (sessionId) {
        await api.setSessionModel(sessionId, connectionId, modelId);
        set({
          sessions: get().sessions.map((item) =>
            item.id === sessionId ? { ...item, connectionId, modelId } : item,
          ),
        });
      }
    } catch (error) {
      set({ activeConnectionId: previousConnection, activeModelId: previousModel });
      toast.error(t("store.setModelError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  setThinking: async (level) => {
    const sessionId = get().activeSessionId;
    const previous = get().thinkingLevel;
    set({ thinkingLevel: level });
    if (!sessionId) return;
    try {
      await api.setSessionThinking(sessionId, level);
      set({
        sessions: get().sessions.map((item) =>
          item.id === sessionId ? { ...item, thinkingLevel: level } : item,
        ),
      });
    } catch (error) {
      set({ thinkingLevel: previous });
      toast.error(t("store.setThinkingError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  setExecutionMode: async (mode) => {
    const sessionId = get().activeSessionId;
    const previous = get().executionMode;
    set({ executionMode: mode });
    if (!sessionId) return;
    try {
      await api.setSessionExecutionMode(sessionId, mode);
      set({
        sessions: get().sessions.map((item) =>
          item.id === sessionId ? { ...item, executionMode: mode } : item,
        ),
      });
    } catch (error) {
      set({ executionMode: previous });
      toast.error(t("store.setExecutionModeError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  addAttachments: async () => {
    try {
      const files = await api.pickAttachments();
      if (!files.length) return;
      const { next, oversized } = admitAttachments(get().attachments, files);
      if (oversized.length) toastOversized(oversized);
      if (next.length !== get().attachments.length) set({ attachments: next });
    } catch (error) {
      toast.error(t("store.attachFileError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  attachPaths: async (paths) => {
    if (!paths.length) return;
    try {
      const { accepted, rejected } = await api.describeAttachments(paths);
      if (rejected.length) {
        toast.error(t("store.someFilesRejected"), {
          description: rejected
            .map((entry) => `${entry.path.split(/[\\/]/).pop() ?? entry.path} — ${entry.reason}`)
            .join("; "),
        });
      }
      const { next, oversized } = admitAttachments(get().attachments, accepted);
      if (oversized.length) toastOversized(oversized);
      if (next.length !== get().attachments.length) set({ attachments: next });
    } catch (error) {
      toast.error(t("store.attachFileError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  removeAttachment: (path) =>
    set({ attachments: get().attachments.filter((item) => item.path !== path) }),

  refreshPi: async () => {
    try {
      const pi = await api.getPiStatus();
      set({ pi });
    } catch (error) {
      toast.error(t("store.refreshRuntimeError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  refreshContextStats: async (sessionId) => {
    try {
      const stats = await api.getSessionContextStats(sessionId);
      set({ contextStats: { ...get().contextStats, [sessionId]: stats } });
    } catch {
      // Context telemetry is optional; a missing provider usage must not break chat.
    }
  },

  refreshContextPreview: async () => {
    const connectionId = get().activeConnectionId || get().defaultConnectionId;
    const modelId = get().activeModelId || get().defaultModelId;
    const session = get().sessions.find((item) => item.id === get().activeSessionId);
    const projectId = get().activeProjectId ?? session?.projectId ?? null;
    set({ draftContextLoading: true });
    try {
      const stats = await api.getContextPreview({
        connectionId,
        modelId,
        projectId,
        mcpIds: get().sessionMcp,
        executionMode: get().executionMode,
      });
      set({ draftContextStats: stats, draftContextLoading: false });
    } catch {
      // The preview is optional; a session is still usable without it.
      set({ draftContextLoading: false });
    }
  },

  compactContext: async () => {
    const sessionId = get().activeSessionId;
    if (!sessionId) return;
    try {
      await api.compactSessionContext(sessionId);
      toast.success(t("store.compactContextSuccess"));
      await get().refreshContextStats(sessionId);
    } catch (error) {
      toast.error(t("store.compactContextError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  },

  insertTemplate: (template) => {
    const active = new Set(get().servers.filter((server) => server.enabled).map((server) => server.id));
    const mcp = Array.from(new Set([...get().sessionMcp, ...template.mcpIds.filter((id) => active.has(id))]));
    set({ draft: template.prompt, sessionMcp: mcp, panel: null });
    const sessionId = get().activeSessionId;
    if (sessionId) {
      void api.setSessionMcp(sessionId, mcp).then(() => {
        set({
          sessions: get().sessions.map((item) =>
            item.id === sessionId ? { ...item, mcpIds: mcp } : item,
          ),
        });
      });
    } else {
      void get().refreshContextPreview();
    }
    window.setTimeout(() => {
      document.getElementById("composer-input")?.focus();
    }, 60);
  },
}));

/**
 * One `pi://events` batch: the events belong to a single session and must be
 * replayed in order. Every per-event rule stays in `handlePiEvent`.
 */
export function handlePiEvents(
  payload: PiEventsEnvelope,
  get: () => AppStore,
  set: (partial: Partial<AppStore>) => void,
) {
  for (const event of payload.events) {
    handlePiEvent({ sessionId: payload.sessionId, event }, get, set);
  }
}

/**
 * The single per-event reducer. Exported for the store tests; the batched
 * listener hands every event of a batch here.
 */
export function handlePiEvent(
  payload: { sessionId: string; event: PiEvent },
  get: () => AppStore,
  set: (partial: Partial<AppStore>) => void,
) {
  const { sessionId, event } = payload;

  // A late event for a chat this client never had (or already deleted) would
  // only leave an inert run entry behind: ignore it unless the run exists or
  // the session is still in the list.
  const previous = get().runStates[sessionId];
  if (!previous && !get().sessions.some((session) => session.id === sessionId)) return;

  // A revision drain is never silent: show the reason even when the chat is in
  // the background, because its warm context (and MCP connections) just went
  // away and the next prompt pays a cold start.
  if (event.type === "context_restarted") {
    toast.warning(t("store.contextRestarted"), { description: event.reason });
    void get().refreshContextStats(sessionId);
  }

  // Every event belongs to exactly one session: apply it to that session's run
  // whether the chat is on screen or not. The old global gate is gone, and with
  // it the auto-deny: a background chat keeps streaming and its approval waits
  // for the user instead of being rejected behind their back.
  const runStates = applyPiEvent(get().runStates, sessionId, event);
  set({ runStates });

  // The transcript is per session too. A background chat accumulates its own
  // messages so switching back shows them, and only the visible chat is
  // mirrored into `messages` — a background `done` never rewrites the chat the
  // user is reading.
  //
  // The row to patch is the run's stream target, not "the last message that
  // still says streaming": an `error` annotates the turn and would otherwise
  // make every later delta and the closing `done` miss the row.
  const targetId = previous?.streamingMessageId ?? null;
  const patchStream = (
    patch: (message: ChatMessage) => ChatMessage,
    target: string | null = targetId,
  ) => {
    const partial = patchTranscript(get(), sessionId, target, patch);
    if (partial) set(partial);
  };
  // Commands of this chat. An unchanged list writes nothing, so a stream of
  // unrelated events never re-renders the task pill.
  const patchTasks = (update: (tasks: SessionTask[]) => SessionTask[]) => {
    const before = get().tasksBySession[sessionId] ?? [];
    const after = update(before);
    if (after === before) return;
    set({ tasksBySession: { ...get().tasksBySession, [sessionId]: after } });
  };

  switch (event.type) {
    case "text_delta":
      patchStream((message) => ({
        ...message,
        content: message.content + event.delta,
      }));
      break;
    case "thinking_delta":
      patchStream((message) => ({
        ...message,
        thinking: (message.thinking ?? "") + event.delta,
      }));
      break;
    case "tool_call_start":
      patchStream((message) => ({
        ...message,
        toolCalls: upsertToolCall(message.toolCalls, event.toolCall),
      }));
      if (isTaskTool(event.toolCall)) {
        patchTasks((tasks) => upsertTask(tasks, taskOf(event.toolCall)));
      }
      break;
    case "tool_execution_update":
      patchTasks((tasks) => {
        const index = tasks.findIndex((task) => task.id === event.toolCallId);
        // Without its `tool_call_start` there is no title to show: a chunk on
        // its own is not a task.
        if (index === -1) return tasks;
        const next = [...tasks];
        next[index] = appendTaskOutput(next[index], event.output);
        return next[index] === tasks[index] ? tasks : next;
      });
      break;
    case "tool_call_result":
      patchStream((message) => ({
        ...message,
        toolCalls: message.toolCalls.map((call) =>
          call.id === event.toolCallId
            ? {
                ...call,
                result: event.result,
                status: event.status,
                durationMs: event.durationMs,
              }
            : call,
        ),
      }));
      patchTasks((tasks) => {
        const index = tasks.findIndex((task) => task.id === event.toolCallId);
        if (index === -1) return tasks;
        const next = [...tasks];
        next[index] = settleTask(
          next[index],
          event.status === "error" ? "error" : "done",
          event.durationMs,
          event.result.text ?? null,
        );
        return next;
      });
      break;
    case "segment_closed":
      // `intermediate` moves the streamed text into the chronology, `final`
      // makes it the answer, `thought` stores one closed thinking block and
      // empties the live buffer, so the next step starts a new row. `content`
      // never holds both.
      if (event.kind === "thought") {
        patchStream((message) => ({
          ...message,
          thinking: "",
          timeline: [
            ...(message.timeline ?? []),
            {
              kind: "thought",
              text: event.text,
              afterTools: event.afterTools,
              ...(event.durationMs === undefined ? {} : { durationMs: event.durationMs }),
            },
          ],
        }));
        break;
      }
      patchStream((message) =>
        event.kind === "final"
          ? { ...message, content: event.text }
          : {
              ...message,
              content: "",
              timeline: [
                ...(message.timeline ?? []),
                { kind: "note", text: event.text, afterTools: event.afterTools },
              ],
            },
      );
      break;
    case "steps_updated":
      patchStream((message) => ({ ...message, steps: event.steps }));
      break;
    case "tool_approval_request":
      notifyDesktop(
        t("chat.notify.approvalNeeded"),
        event.title || event.message,
        get().desktopNotifications,
      );
      break;
    case "usage_updated":
      void get().refreshContextStats(sessionId);
      break;
    case "context_restarted":
      // The notice was raised above, before the transcript handling.
      break;
    case "error":
      toast.error(t("store.agentError"), { description: event.message });
      // Annotation, not an ending: keep the row streaming so the rest of the
      // answer still lands; `done` settles the final status.
      patchStream((message) => ({
        ...message,
        error: event.message,
      }));
      void get().refreshContextStats(sessionId);
      break;
    case "done": {
      const run = runStates[sessionId];
      const finishedId = targetId ?? event.messageId;
      // The row may be renamed to the authoritative id, so the reconcile below
      // must keep the new id, not the placeholder one.
      const keepId = event.messageId || finishedId;
      patchStream(
        (message) => ({
          ...message,
          id: event.messageId || message.id,
          // The run buffer is the truth for this turn: a placeholder re-read from
          // SQLite may still be empty while the text was streamed in memory.
          content: run?.text || message.content,
          thinking: run?.thinking || message.thinking,
          status: message.error ? "error" : event.stopped ? "stopped" : "done",
        }),
        finishedId,
      );
      void api
        .listSessions()
        .then((sessions) => {
          set({ sessions });
        })
        .catch((error) => {
          // The turn is already settled; only the sidebar refresh failed. Say so
          // instead of leaving an unhandled rejection in the console.
          toast.error(t("store.refreshSessionsError"), {
            description: error instanceof Error ? error.message : String(error),
          });
        });
      void get().refreshGlobalSkills();
      void get().refreshSlashCommands();
      // A chat opened (or reloaded) mid-turn skipped its settled history and
      // side questions while the turn owned the transcript. Now that the turn
      // is over, reconcile every chat — including a background one — so the
      // in-memory buffer cannot drift from the authoritative masked row in
      // SQLite.
      void get().refreshSessionHistory(sessionId, keepId);
      if (!event.stopped) {
        const title =
          get().sessions.find((s) => s.id === sessionId)?.title ?? "G Harness";
        notifyDesktop(t("chat.notify.turnDone"), title, get().desktopNotifications);
      }
      break;
    }
    default:
      break;
  }
}

export function handleBgTaskEvent(
  event: BgTaskEvent,
  get: () => AppStore,
  set: (partial: Partial<AppStore>) => void,
) {
  const sessionId = event.sessionId;
  const before = get().bgTasksBySession[sessionId] ?? [];
  let after = before;
  switch (event.type) {
    case "started": {
      const next = sessionTaskFromBackground(event.task);
      const index = before.findIndex((item) => item.id === next.id);
      after =
        index === -1
          ? [...before, next]
          : before.map((item, i) => (i === index ? next : item));
      break;
    }
    case "output": {
      let changed = false;
      after = before.map((item) => {
        if (item.id !== event.taskId) return item;
        changed = true;
        return appendTaskOutput(item, event.chunk);
      });
      if (!changed) return;
      break;
    }
    case "exited": {
      let changed = false;
      after = before.map((item) => {
        if (item.id !== event.taskId) return item;
        changed = true;
        return {
          ...item,
          status: event.status,
          durationMs: event.durationMs,
          exitCode: event.exitCode ?? null,
        };
      });
      if (!changed) return;
      break;
    }
  }
  if (after === before) return;
  set({ bgTasksBySession: { ...get().bgTasksBySession, [sessionId]: after } });
}

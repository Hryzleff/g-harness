import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import { t, type Locale } from "./i18n";
import type {
  Attachment,
  AuditEvent,
  BackgroundTask,
  BgTaskEvent,
  Bootstrap,
  BundleExportSummary,
  BundleImportSummary,
  ContextPreviewInput,
  ContextStats,
  CreateProjectInput,
  CreatePromptInput,
  CreateSessionInput,
  CreateSkillInput,
  DlpDownloadProgress,
  DlpPackInfo,
  DlpTestResult,
  DroppedFiles,
  HandoffResult,
  ImportLocalDlpRequest,
  LearningApplyReport,
  McpServer,
  McpServerInput,
  ModelConnection,
  ModelConnectionInput,
  OAuthEvent,
  OAuthStatus,
  PiCatalogModel,
  RemoteModel,
  MaskingPolicy,
  PiEventsEnvelope,
  PiStatus,
  Project,
  ProjectContextBreakdown,
  PromptRecord,
  ProxyConfig,
  SavePresidioEndpointRequest,
  ScheduledJob,
  SearchHit,
  SecurityStatus,
  SendPromptResult,
  Session,
  SessionMessages,
  SideQuestion,
  Skill,
  SkillScopeInput,
  SlashCommand,
  SmartDlpStatus,
  TurnCheckpoint,
  UpdateProjectInput,
  UpdatePromptInput,
  UpdateSkillInput,
  UsageAnalytics,
  VaultEntry,
  WorktreeStatus,
} from "./types";

/**
 * The harness runs only inside Tauri. A regular browser has no Rust backend,
 * SQLite or system keyring, so instead of demo data it returns an explicit error.
 */
export const isTauri =
  typeof window !== "undefined" &&
  ("__TAURI_INTERNALS__" in window || "__TAURI__" in window);

function requireTauri(): void {
  if (!isTauri) throw new Error(t("api.notTauri"));
}

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  requireTauri();
  try {
    return await tauriInvoke<T>(command, args);
  } catch (error) {
    throw new Error(typeof error === "string" ? error : String(error));
  }
}

export async function getBootstrap(): Promise<Bootstrap> {
  return call<Bootstrap>("get_bootstrap");
}

export async function listSessions(): Promise<Session[]> {
  return call<Session[]>("list_sessions", { query: null, mcp: null });
}

export async function getMessages(sessionId: string): Promise<SessionMessages> {
  return call<SessionMessages>("get_session_messages", { sessionId });
}

export async function createSession(input: CreateSessionInput): Promise<Session> {
  return call<Session>("create_session", { input });
}

export async function sendPrompt(
  sessionId: string,
  text: string,
  attachments: Attachment[],
): Promise<SendPromptResult> {
  return call<SendPromptResult>("send_prompt", {
    input: { sessionId, text, attachments },
  });
}

export async function cancelGeneration(sessionId: string): Promise<void> {
  await call<void>("cancel_generation", { sessionId });
}

export async function getSessionContextStats(sessionId: string): Promise<ContextStats> {
  return call<ContextStats>("get_session_context_stats", { sessionId });
}

export async function getContextPreview(input: ContextPreviewInput): Promise<ContextStats> {
  return call<ContextStats>("get_context_preview", { input });
}

export async function compactSessionContext(sessionId: string): Promise<void> {
  await call<void>("compact_session_context", { sessionId });
}

export async function respondToolApproval(
  sessionId: string,
  approvalId: string,
  approved: boolean,
  rememberScope?: boolean,
): Promise<string[]> {
  return call<string[]>("respond_tool_approval", {
    sessionId,
    approvalId,
    approved,
    ...(rememberScope ? { rememberScope: true } : {}),
  });
}

export async function togglePin(sessionId: string, pinned: boolean): Promise<void> {
  await call<void>("toggle_pin", { sessionId, pinned });
}

export async function deleteSession(sessionId: string): Promise<void> {
  await call<void>("delete_session", { sessionId });
}

export async function renameSession(sessionId: string, title: string): Promise<void> {
  await call<void>("rename_session", { sessionId, title });
}

export async function setSessionMcp(sessionId: string, mcpIds: string[]): Promise<void> {
  await call<void>("set_session_mcp", { sessionId, mcpIds });
}

export async function setMcpEnabled(serverId: string, enabled: boolean): Promise<void> {
  await call<void>("set_mcp_enabled", { serverId, enabled });
}

export async function healthcheck(serverId: string): Promise<McpServer> {
  return call<McpServer>("mcp_healthcheck", { serverId });
}

export async function upsertMcpServer(input: McpServerInput): Promise<McpServer> {
  return call<McpServer>("upsert_mcp_server", { input });
}

export async function deleteMcpServer(serverId: string): Promise<void> {
  await call<void>("delete_mcp_server", { serverId });
}

export async function setBuiltinToolEnabled(
  toolId: string,
  enabled: boolean,
): Promise<void> {
  await call<void>("set_builtin_tool_enabled", { toolId, enabled });
}

export async function setSessionModel(
  sessionId: string,
  connectionId: string,
  modelId: string,
): Promise<void> {
  await call<void>("set_session_model", { sessionId, connectionId, modelId });
}

export async function setSessionThinking(
  sessionId: string,
  level: string,
): Promise<void> {
  await call<void>("set_session_thinking", { sessionId, level });
}

export async function setSessionExecutionMode(
  sessionId: string,
  mode: string,
): Promise<void> {
  await call<void>("set_session_execution_mode", { sessionId, mode });
}

export async function setDefaultModel(
  connectionId: string,
  modelId: string,
): Promise<void> {
  await call<void>("set_default_model", { connectionId, modelId });
}

export async function createProject(input: CreateProjectInput): Promise<Project> {
  return call<Project>("create_project", { input });
}

export async function updateProject(
  projectId: string,
  input: UpdateProjectInput,
): Promise<Project> {
  return call<Project>("update_project", { projectId, input });
}

export async function deleteProject(projectId: string): Promise<void> {
  await call<void>("delete_project", { projectId });
}

export async function addProjectFolder(
  projectId: string,
  folderPath: string,
): Promise<Project> {
  return call<Project>("add_project_folder", { projectId, folderPath });
}

export async function removeProjectFolder(
  projectId: string,
  folderPath: string,
): Promise<Project> {
  return call<Project>("remove_project_folder", { projectId, folderPath });
}

export async function getProjectCustomizations(
  projectId: string,
): Promise<ProjectContextBreakdown> {
  return call<ProjectContextBreakdown>("get_project_customizations", { projectId });
}

/** Without a project this is the global store; with one it is project + repo + global. */
export async function listSkills(projectId?: string | null): Promise<Skill[]> {
  return call<Skill[]>("list_skills", { projectId: projectId ?? null });
}

export async function createSkill(input: CreateSkillInput): Promise<Skill> {
  return call<Skill>("create_skill", { input });
}

export async function updateSkill(input: UpdateSkillInput): Promise<Skill> {
  return call<Skill>("update_skill", { input });
}

export async function deleteSkill(skillId: string): Promise<void> {
  await call<void>("delete_skill", { skillId });
}

export async function duplicateSkill(skillId: string, newSlug: string): Promise<Skill> {
  return call<Skill>("duplicate_skill", { skillId, newSlug });
}

export async function importSkillFile(
  scope: SkillScopeInput,
  sourcePath: string,
  slug?: string | null,
): Promise<Skill> {
  return call<Skill>("import_skill_file", {
    scope: scope.scope,
    projectId: scope.projectId ?? null,
    sourcePath,
    slug: slug ?? null,
  });
}

export async function forkSkillToProject(
  globalSkillId: string,
  projectId: string,
): Promise<Skill> {
  return call<Skill>("fork_skill_to_project", { skillId: globalSkillId, projectId });
}

export async function toggleGlobalSkill(skillId: string, enabled: boolean): Promise<void> {
  await call<void>("toggle_global_skill", { skillId, enabled });
}

export async function toggleProjectSkill(
  projectId: string,
  skillId: string,
  enabled: boolean,
): Promise<void> {
  await call<void>("toggle_project_skill", { projectId, skillId, enabled });
}

export async function listPrompts(projectId?: string | null): Promise<PromptRecord[]> {
  return call<PromptRecord[]>("list_prompts", { projectId: projectId ?? null });
}

export async function createPrompt(input: CreatePromptInput): Promise<PromptRecord> {
  return call<PromptRecord>("create_prompt", { input });
}

export async function updatePrompt(input: UpdatePromptInput): Promise<PromptRecord> {
  return call<PromptRecord>("update_prompt", { input });
}

export async function deletePrompt(promptId: string): Promise<void> {
  await call<void>("delete_prompt", { promptId });
}

export async function importMcpJson(json: string): Promise<McpServer[]> {
  return call<McpServer[]>("import_mcp_json", { json });
}

export async function getGlobalRules(): Promise<string> {
  return call<string>("get_global_rules");
}

export async function getUiScale(): Promise<number> {
  return call<number>("get_ui_scale");
}

export async function setUiScale(scale: number): Promise<number> {
  return call<number>("set_ui_scale", { scale });
}

export async function getUiLocale(): Promise<Locale> {
  return call<Locale>("get_ui_locale");
}

export async function setUiLocale(locale: Locale): Promise<Locale> {
  return call<Locale>("set_ui_locale", { locale });
}

export async function setGlobalRules(markdown: string): Promise<void> {
  await call<void>("set_global_rules", { markdown });
}

export async function toggleProjectRuleFile(
  projectId: string,
  path: string,
  enabled: boolean,
): Promise<void> {
  await call<void>("toggle_project_rule_file", { projectId, path, enabled });
}

export async function setProjectInheritGlobalRules(
  projectId: string,
  inherit: boolean,
): Promise<void> {
  await call<void>("set_project_inherit_global_rules", { projectId, inherit });
}

export async function moveSessionToProject(
  sessionId: string,
  projectId: string | null,
): Promise<void> {
  await call<void>("move_session_to_project", { sessionId, projectId });
}

export type ListAuditEventsOptions = {
  limit?: number;
  kind?: string;
  query?: string;
  sessionId?: string;
  projectId?: string;
};

export async function listAuditEvents(
  limitOrOptions: number | ListAuditEventsOptions = 200,
): Promise<AuditEvent[]> {
  const options =
    typeof limitOrOptions === "number" ? { limit: limitOrOptions } : limitOrOptions;
  return call<AuditEvent[]>("list_audit_events", {
    limit: options.limit,
    kind: options.kind || undefined,
    query: options.query || undefined,
    sessionId: options.sessionId || undefined,
    projectId: options.projectId || undefined,
  });
}

export async function listAuditKinds(): Promise<string[]> {
  return call<string[]>("list_audit_kinds");
}

export async function exportAuditLog(options: {
  path: string;
  format: "csv" | "jsonl";
  kind?: string;
  query?: string;
  limit?: number;
}): Promise<number> {
  return call<number>("export_audit_log", {
    path: options.path,
    format: options.format,
    kind: options.kind || undefined,
    query: options.query || undefined,
    limit: options.limit,
  });
}

export async function searchMessages(
  query: string,
  projectId?: string | null,
  limit = 20,
): Promise<SearchHit[]> {
  return call<SearchHit[]>("search_messages", {
    query,
    projectId: projectId ?? undefined,
    limit,
  });
}

export async function exportSessionMarkdown(
  sessionId: string,
  path: string,
  unmask: boolean,
): Promise<number> {
  return call<number>("export_session_markdown", {
    sessionId,
    path,
    unmask,
  });
}

export async function pickSaveFile(
  defaultPath: string,
  filterName: string,
  extensions: string[],
): Promise<string | null> {
  requireTauri();
  const selection = await saveDialog({
    defaultPath,
    filters: [{ name: filterName, extensions }],
  });
  return typeof selection === "string" && selection.trim().length > 0 ? selection : null;
}

export async function getProxyConfig(): Promise<ProxyConfig> {
  return call<ProxyConfig>("get_proxy_config");
}

export async function setProxyConfig(config: ProxyConfig): Promise<ProxyConfig> {
  return call<ProxyConfig>("set_proxy_config", { config });
}

export async function testProxyConnection(url?: string): Promise<string> {
  return call<string>("test_proxy_connection", { url: url?.trim() || undefined });
}

export async function getSecurityStatus(): Promise<SecurityStatus> {
  return call<SecurityStatus>("get_security_status");
}

export async function pickCaBundleFile(): Promise<string | null> {
  requireTauri();
  const selection = await openDialog({
    multiple: false,
    directory: false,
    filters: [{ name: "Certificates", extensions: ["pem", "crt", "cer"] }],
  });
  return typeof selection === "string" && selection.trim().length > 0 ? selection : null;
}

export async function listSessionCheckpoints(sessionId: string): Promise<TurnCheckpoint[]> {
  return call<TurnCheckpoint[]>("list_session_checkpoints", { sessionId });
}

export async function rollbackCheckpoint(checkpointId: string): Promise<number> {
  return call<number>("rollback_checkpoint", { checkpointId });
}

export async function forkSession(sessionId: string, messageId: string): Promise<Session> {
  return call<Session>("fork_session", { sessionId, messageId });
}

export async function handoffSession(
  sessionId: string,
  focus?: string | null,
): Promise<HandoffResult> {
  return call<HandoffResult>("handoff_session", {
    sessionId,
    focus: focus ?? null,
  });
}

export async function createSessionWorktree(
  sessionId: string,
  branchHint?: string | null,
): Promise<Session> {
  return call<Session>("create_session_worktree", {
    sessionId,
    branchHint: branchHint ?? null,
  });
}

export async function getSessionWorktreeStatus(
  sessionId: string,
): Promise<WorktreeStatus | null> {
  return call<WorktreeStatus | null>("get_session_worktree_status", { sessionId });
}

export async function mergeSessionWorktree(
  sessionId: string,
  commitMessage?: string | null,
): Promise<Session> {
  return call<Session>("merge_session_worktree", {
    sessionId,
    commitMessage: commitMessage ?? null,
  });
}

export async function discardSessionWorktree(sessionId: string): Promise<Session> {
  return call<Session>("discard_session_worktree", { sessionId });
}

export async function truncateSessionFromMessage(
  sessionId: string,
  messageId: string,
): Promise<number> {
  return call<number>("truncate_session_from_message", { sessionId, messageId });
}

export async function batchDlpFolder(options: {
  sessionId: string;
  folderPath: string;
  outputDir: string;
  mode: "mask" | "unmask";
}): Promise<{ processedFiles: number; mode: string; outputDir: string }> {
  return call("batch_dlp_folder", options);
}

export async function getUsageAnalytics(): Promise<UsageAnalytics> {
  return call<UsageAnalytics>("get_usage_analytics");
}

export async function getDesktopNotifications(): Promise<boolean> {
  return call<boolean>("get_desktop_notifications");
}

export async function setDesktopNotifications(enabled: boolean): Promise<boolean> {
  return call<boolean>("set_desktop_notifications", { enabled });
}

export async function getMonthlyBudget(): Promise<number | null> {
  return call<number | null>("get_monthly_budget");
}

export async function setMonthlyBudget(budget: number | null): Promise<number | null> {
  return call<number | null>("set_monthly_budget", { budget });
}

export async function pickFolder(): Promise<string | null> {
  requireTauri();
  const selection = await openDialog({ directory: true, multiple: false });
  return typeof selection === "string" ? selection : null;
}

/** Opens an existing file with the OS default handler. */
export async function openProjectPath(path: string, sessionId: string): Promise<void> {
  await call<void>("open_project_path", { path, sessionId });
}

/** Resolves a local HTML/SVG file or http(s) URL in the built-in Preview panel. */
export async function openPreview(
  sessionId: string,
  target: string,
  title?: string,
): Promise<import("./types").PreviewPayload> {
  return call<import("./types").PreviewPayload>("open_preview", {
    sessionId,
    target,
    title: title ?? null,
  });
}

/** Opens a validated http:// or https:// URL in the OS default browser. */
export async function openExternalUrl(url: string): Promise<void> {
  await call<void>("open_external_url", { url });
}

export async function getPiStatus(): Promise<PiStatus> {
  return call<PiStatus>("get_pi_status");
}

export async function upsertModelConnection(
  input: ModelConnectionInput,
): Promise<ModelConnection> {
  return call<ModelConnection>("upsert_model_connection", { input });
}

export async function deleteModelConnection(connectionId: string): Promise<void> {
  await call<void>("delete_model_connection", { connectionId });
}

export async function setBtwModel(modelId: string): Promise<void> {
  await call<void>("set_btw_model", { modelId });
}

export async function setFastModel(spec: string): Promise<void> {
  await call<void>("set_fast_model", { spec });
}

export async function setOracleModel(spec: string): Promise<void> {
  await call<void>("set_oracle_model", { spec });
}

export async function setTruncation(headLines: number, tailLines: number): Promise<void> {
  await call<void>("set_truncation", { headLines, tailLines });
}

export async function getMaskingPolicy(projectId?: string | null): Promise<MaskingPolicy> {
  return call<MaskingPolicy>("get_masking_policy", { projectId: projectId ?? null });
}

export async function setMaskingPolicy(
  projectId: string | null,
  policy: MaskingPolicy,
): Promise<MaskingPolicy> {
  return call<MaskingPolicy>("set_masking_policy", { projectId, policy });
}

export async function getSessionVault(sessionId: string): Promise<VaultEntry[]> {
  return call<VaultEntry[]>("get_session_vault", { sessionId });
}

export async function addVaultTerm(
  sessionId: string,
  original: string,
  category?: string,
): Promise<VaultEntry[]> {
  return call<VaultEntry[]>("add_vault_term", {
    sessionId,
    original,
    category: category ?? null,
  });
}

export async function removeVaultEntry(sessionId: string, token: string): Promise<VaultEntry[]> {
  return call<VaultEntry[]>("remove_vault_entry", { sessionId, token });
}

export async function clearSessionVault(sessionId: string): Promise<VaultEntry[]> {
  return call<VaultEntry[]>("clear_session_vault", { sessionId });
}

export async function getVaultTtlDays(): Promise<number> {
  return call<number>("get_vault_ttl_days");
}

export async function setVaultTtlDays(days: number): Promise<number> {
  return call<number>("set_vault_ttl_days", { days });
}

export async function purgeExpiredVaults(): Promise<number> {
  return call<number>("purge_expired_vaults");
}

export async function listDlpPacks(projectId?: string | null): Promise<DlpPackInfo[]> {
  return call<DlpPackInfo[]>("list_dlp_packs", { projectId: projectId ?? null });
}

export async function importDlpPack(opts: {
  rawJson?: string | null;
  filePath?: string | null;
  projectId?: string | null;
}): Promise<DlpPackInfo> {
  return call<DlpPackInfo>("import_dlp_pack", {
    rawJson: opts.rawJson ?? null,
    filePath: opts.filePath ?? null,
    projectId: opts.projectId ?? null,
  });
}

export async function deleteDlpPack(
  packId: string,
  projectId?: string | null,
): Promise<DlpPackInfo[]> {
  return call<DlpPackInfo[]>("delete_dlp_pack", {
    packId,
    projectId: projectId ?? null,
  });
}

export async function exportDlpPack(
  packId: string,
  projectId?: string | null,
): Promise<string> {
  return call<string>("export_dlp_pack", {
    packId,
    projectId: projectId ?? null,
  });
}

export async function testDlpProfile(
  sampleText: string,
  projectId?: string | null,
): Promise<DlpTestResult> {
  return call<DlpTestResult>("test_dlp_profile", {
    sampleText,
    projectId: projectId ?? null,
  });
}

export async function getSmartDlpStatus(): Promise<SmartDlpStatus> {
  return call<SmartDlpStatus>("get_smart_dlp_status");
}

export async function installSmartDlpModel(modelId?: string | null): Promise<SmartDlpStatus> {
  return call<SmartDlpStatus>("install_smart_dlp_model", { modelId: modelId ?? null });
}

export async function selectSmartDlpModel(modelId: string): Promise<SmartDlpStatus> {
  return call<SmartDlpStatus>("select_smart_dlp_model", { modelId });
}

export async function removeSmartDlpModel(modelId?: string | null): Promise<SmartDlpStatus> {
  return call<SmartDlpStatus>("remove_smart_dlp_model", { modelId: modelId ?? null });
}

export async function importLocalSmartDlpModel(
  request: ImportLocalDlpRequest,
): Promise<SmartDlpStatus> {
  return call<SmartDlpStatus>("import_local_smart_dlp_model", { request });
}

export async function savePresidioSmartDlpEndpoint(
  request: SavePresidioEndpointRequest,
): Promise<SmartDlpStatus> {
  return call<SmartDlpStatus>("save_presidio_smart_dlp_endpoint", { request });
}

export async function testSmartDlpModel(
  sampleText: string,
  modelId?: string | null,
): Promise<DlpTestResult> {
  return call<DlpTestResult>("test_smart_dlp_model", {
    modelId: modelId ?? null,
    sampleText,
  });
}

export async function getWarmSpare(): Promise<boolean> {
  return call<boolean>("get_warm_spare");
}

export async function setWarmSpare(enabled: boolean): Promise<boolean> {
  return call<boolean>("set_warm_spare", { enabled });
}

export async function fetchRemoteModels(
  baseUrl: string,
  apiKey: string,
  protocol: string,
  connectionId?: string | null,
): Promise<string[]> {
  return call<string[]>("fetch_remote_models", { baseUrl, apiKey, protocol, connectionId });
}

export async function fetchRemoteModelCatalog(
  baseUrl: string,
  apiKey: string,
  protocol: string,
  provider: string,
  connectionId?: string | null,
): Promise<RemoteModel[]> {
  return call<RemoteModel[]>("fetch_remote_model_catalog", {
    baseUrl,
    apiKey,
    protocol,
    provider,
    connectionId,
  });
}

export async function discoverProviderModels(
  connectionId: string,
): Promise<PiCatalogModel[]> {
  return call<PiCatalogModel[]>("discover_provider_models", { connectionId });
}

export async function startProviderOAuth(provider: string): Promise<OAuthEvent> {
  return call<OAuthEvent>("start_provider_oauth", { provider });
}

export async function submitProviderOAuth(
  provider: string,
  value: string,
): Promise<void> {
  await call<void>("submit_provider_oauth", { provider, value });
}

export async function cancelProviderOAuth(provider: string): Promise<void> {
  await call<void>("cancel_provider_oauth", { provider });
}

export async function checkProviderAuth(provider: string): Promise<OAuthStatus> {
  return call<OAuthStatus>("check_provider_auth", { provider });
}

export async function logoutProvider(provider: string): Promise<void> {
  await call<void>("logout_provider", { provider });
}

export async function onProviderOAuth(
  handler: (event: OAuthEvent) => void,
): Promise<() => void> {
  requireTauri();
  return listen<OAuthEvent>("provider://oauth", (event) => handler(event.payload));
}

export async function listSlashCommands(projectId: string | null): Promise<SlashCommand[]> {
  return call<SlashCommand[]>("list_slash_commands", { projectId });
}

export async function setSessionGoal(
  sessionId: string,
  goal: string | null,
): Promise<Session> {
  return call<Session>("set_session_goal", { sessionId, goal });
}

export async function applyLearningProposal(
  sessionId: string,
  messageId: string,
  proposalJson: string,
): Promise<LearningApplyReport> {
  return call<LearningApplyReport>("apply_learning_proposal", {
    sessionId,
    messageId,
    proposalJson,
  });
}

export async function listSideQuestions(sessionId: string): Promise<SideQuestion[]> {
  return call<SideQuestion[]>("list_side_questions", { sessionId });
}

export async function runSideQuestion(
  sessionId: string,
  question: string,
): Promise<SideQuestion> {
  return call<SideQuestion>("run_side_question", { sessionId, question });
}

export async function runOracleQuestion(
  sessionId: string,
  question: string,
): Promise<SideQuestion> {
  return call<SideQuestion>("run_oracle_question", { sessionId, question });
}

export async function onPiEvents(
  handler: (payload: PiEventsEnvelope) => void,
): Promise<() => void> {
  requireTauri();
  return listen<PiEventsEnvelope>("pi://events", (event) => handler(event.payload));
}

export async function onSessionVaultUpdated(
  handler: (payload: { sessionId: string; entries: VaultEntry[] }) => void,
): Promise<() => void> {
  requireTauri();
  return listen<{ sessionId: string; entries: VaultEntry[] }>("session-vault-updated", (event) =>
    handler(event.payload),
  );
}

export async function onCheckpointCreated(
  handler: (payload: { sessionId: string; checkpoint: TurnCheckpoint }) => void,
): Promise<() => void> {
  requireTauri();
  return listen<{ sessionId: string; checkpoint: TurnCheckpoint }>(
    "session-checkpoint-created",
    (event) => handler(event.payload),
  );
}

export async function onDlpDownloadProgress(
  handler: (payload: DlpDownloadProgress) => void,
): Promise<() => void> {
  requireTauri();
  return listen<DlpDownloadProgress>("dlp-download-progress", (event) => handler(event.payload));
}

export async function listBackgroundTasks(sessionId: string): Promise<BackgroundTask[]> {
  return call<BackgroundTask[]>("list_background_tasks", { sessionId });
}

export async function killBackgroundTask(
  sessionId: string,
  taskId: string,
): Promise<BackgroundTask> {
  return call<BackgroundTask>("kill_background_task", { sessionId, taskId });
}

export async function onBgTaskEvent(handler: (event: BgTaskEvent) => void): Promise<() => void> {
  requireTauri();
  return listen<BgTaskEvent>("bg-task-event", (event) => handler(event.payload));
}

export async function onAppUpdateProgress(
  handler: (event: import("./types").AppUpdateProgress) => void,
): Promise<() => void> {
  requireTauri();
  return listen<import("./types").AppUpdateProgress>("app-update-progress", (event) =>
    handler(event.payload),
  );
}

export async function onPreviewOpen(
  handler: (payload: import("./types").PreviewPayload) => void,
): Promise<() => void> {
  requireTauri();
  return listen<import("./types").PreviewPayload>("preview-open", (event) =>
    handler(event.payload),
  );
}

function extensionOf(name: string): string {
  const parts = name.split(".");
  return parts.length > 1 ? parts.pop()!.toLowerCase() : "file";
}

/** Image extensions pi turns into native `prompt.images` blocks (`image_mime` in pi_bridge.rs). */
const IMAGE_EXTENSIONS = ["png", "jpg", "jpeg", "webp", "gif"];

/** Document extensions that keep the textual/office attachment path. */
const DOCUMENT_EXTENSIONS = [
  "xlsx",
  "xls",
  "xlsm",
  "xlsb",
  "ods",
  "csv",
  "tsv",
  "pdf",
  "docx",
  "sql",
  "json",
  "txt",
  "md",
];

/**
 * Everything the native attachment dialog offers. Images are listed first so the
 * S5 image path is reachable, but both groups stay selectable in one dialog.
 */
export const ATTACHMENT_EXTENSIONS: readonly string[] = [
  ...IMAGE_EXTENSIONS,
  ...DOCUMENT_EXTENSIONS,
];

/** Two named dialog tabs; `ATTACHMENT_EXTENSIONS` is their union. */
export const ATTACHMENT_FILTERS = [
  {
    get name() {
      return t("api.attachments.images");
    },
    extensions: [...IMAGE_EXTENSIONS],
  },
  {
    get name() {
      return t("api.attachments.documents");
    },
    extensions: [...DOCUMENT_EXTENSIONS],
  },
] as const;

/**
 * Client mirror of `pi_bridge::MAX_IMAGE_BYTES`: inline base64 blows up the rpc
 * line, so an image over 10 MiB is refused before the prompt is sent.
 */
export const MAX_IMAGE_BYTES = 10 * 1024 * 1024;

export function isImageAttachment(name: string): boolean {
  return IMAGE_EXTENSIONS.includes(extensionOf(name));
}

/**
 * True only for an image whose size is known to exceed the backend cap. The
 * native dialog reports paths without sizes (`size: 0`), so an unknown size is
 * never a rejection: the Rust side stays authoritative instead of the UI
 * silently dropping a file it cannot measure.
 */
export function isOversizedImage(attachment: Attachment): boolean {
  return attachment.size > MAX_IMAGE_BYTES && isImageAttachment(attachment.name);
}

export async function pickAttachments(): Promise<Attachment[]> {
  requireTauri();
  const selection = await openDialog({
    multiple: true,
    directory: false,
    filters: ATTACHMENT_FILTERS.map((filter) => ({
      name: filter.name,
      extensions: [...filter.extensions],
    })),
  });
  if (!selection) return [];
  const paths = Array.isArray(selection) ? selection : [selection];
  return paths.map((path) => {
    const name = path.split(/[\\/]/).pop() ?? path;
    return { name, path, size: 0, kind: extensionOf(name) };
  });
}

/**
 * Describes paths dropped onto the window. The OS drop reports neither
 * existence nor size, so the backend stats every path and returns refusals
 * explicitly instead of silently attaching an empty entry.
 */
export type {
  AppUpdateInfo,
  AppUpdateProgress,
  ScheduledJob,
  UpsertScheduledJobInput,
} from "./types";

export async function exportProjectBundle(
  projectId: string,
  outputPath: string,
): Promise<BundleExportSummary> {
  return call<BundleExportSummary>("export_project_bundle", { projectId, outputPath });
}

export async function importProjectBundle(
  projectId: string,
  inputPath: string,
): Promise<BundleImportSummary> {
  return call<BundleImportSummary>("import_project_bundle", { projectId, inputPath });
}

export async function listScheduledJobs(): Promise<ScheduledJob[]> {
  return call<ScheduledJob[]>("list_scheduled_jobs");
}

export async function upsertScheduledJob(
  input: import("./types").UpsertScheduledJobInput,
): Promise<ScheduledJob> {
  return call<ScheduledJob>("upsert_scheduled_job", { input });
}

export async function deleteScheduledJob(id: string): Promise<void> {
  await call<void>("delete_scheduled_job", { id });
}

export async function runScheduledJobNow(id: string): Promise<BackgroundTask> {
  return call<BackgroundTask>("run_scheduled_job_now", { id });
}

export async function checkAppUpdate(): Promise<import("./types").AppUpdateInfo> {
  return call<import("./types").AppUpdateInfo>("check_app_update");
}

export async function installAppUpdate(): Promise<import("./types").AppUpdateInfo> {
  return call<import("./types").AppUpdateInfo>("install_app_update");
}

export async function restartApp(): Promise<void> {
  await call<void>("restart_app");
}

export async function pickJsonSaveFile(defaultName: string): Promise<string | null> {
  requireTauri();
  const selection = await saveDialog({
    defaultPath: defaultName,
    filters: [{ name: "JSON", extensions: ["json"] }],
  });
  return typeof selection === "string" ? selection : null;
}

export async function pickJsonOpenFile(): Promise<string | null> {
  requireTauri();
  const selection = await openDialog({
    multiple: false,
    directory: false,
    filters: [{ name: "JSON", extensions: ["json"] }],
  });
  return typeof selection === "string" ? selection : null;
}

export async function describeAttachments(paths: string[]): Promise<DroppedFiles> {
  return call<DroppedFiles>("describe_attachments", { paths });
}

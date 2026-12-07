import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import type {
  Attachment,
  AuditEvent,
  Bootstrap,
  ChatMessage,
  ContextPreviewInput,
  ContextStats,
  CreateProjectInput,
  CreateSessionInput,
  CreateSkillInput,
  McpServer,
  McpServerInput,
  ModelConnection,
  ModelConnectionInput,
  MaskingPolicy,
  PiEventsEnvelope,
  PiStatus,
  Project,
  ProjectContextBreakdown,
  SendPromptResult,
  Session,
  SideQuestion,
  Skill,
  SlashCommand,
  UpdateProjectInput,
} from "./types";

/**
 * The harness runs only inside Tauri. A regular browser has no Rust backend,
 * SQLite or system keyring, so instead of demo data it returns an explicit error.
 */
export const isTauri =
  typeof window !== "undefined" &&
  ("__TAURI_INTERNALS__" in window || "__TAURI__" in window);

const NOT_TAURI =
  "G Harness runs only inside the Tauri app. Start `npm run tauri dev` or the built binary.";

function requireTauri(): void {
  if (!isTauri) throw new Error(NOT_TAURI);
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

export async function getMessages(sessionId: string): Promise<ChatMessage[]> {
  return call<ChatMessage[]>("get_messages", { sessionId });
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
): Promise<void> {
  await call<void>("respond_tool_approval", { sessionId, approvalId, approved });
}

export async function togglePin(sessionId: string, pinned: boolean): Promise<void> {
  await call<void>("toggle_pin", { sessionId, pinned });
}

export async function deleteSession(sessionId: string): Promise<void> {
  await call<void>("delete_session", { sessionId });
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

export async function listSkills(projectId: string): Promise<Skill[]> {
  return call<Skill[]>("list_skills", { projectId });
}

export async function listAllSkills(): Promise<Skill[]> {
  return call<Skill[]>("list_all_skills");
}

export async function toggleProjectSkill(
  projectId: string,
  skillId: string,
  enabled: boolean,
): Promise<void> {
  await call<void>("toggle_project_skill", { projectId, skillId, enabled });
}

export async function createProjectSkill(input: CreateSkillInput): Promise<Skill> {
  return call<Skill>("create_project_skill", { input });
}

export async function moveSessionToProject(
  sessionId: string,
  projectId: string | null,
): Promise<void> {
  await call<void>("move_session_to_project", { sessionId, projectId });
}

export async function listAuditEvents(limit = 200): Promise<AuditEvent[]> {
  return call<AuditEvent[]>("list_audit_events", { limit });
}

export async function pickFolder(): Promise<string | null> {
  requireTauri();
  const selection = await openDialog({ directory: true, multiple: false });
  return typeof selection === "string" ? selection : null;
}

/** Opens an existing file with the OS default handler. */
export async function openProjectPath(path: string): Promise<void> {
  await call<void>("open_project_path", { path });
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

export async function listSlashCommands(projectId: string | null): Promise<SlashCommand[]> {
  return call<SlashCommand[]>("list_slash_commands", { projectId });
}

export async function setSessionGoal(
  sessionId: string,
  goal: string | null,
): Promise<Session> {
  return call<Session>("set_session_goal", { sessionId, goal });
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

export async function onPiEvents(
  handler: (payload: PiEventsEnvelope) => void,
): Promise<() => void> {
  requireTauri();
  return listen<PiEventsEnvelope>("pi://events", (event) => handler(event.payload));
}

function extensionOf(name: string): string {
  const parts = name.split(".");
  return parts.length > 1 ? parts.pop()!.toLowerCase() : "file";
}

export async function pickAttachments(): Promise<Attachment[]> {
  requireTauri();
  const selection = await openDialog({
    multiple: true,
    directory: false,
    filters: [
      {
        name: "Данные и документы",
        extensions: ["csv", "xlsx", "xls", "sql", "json", "txt", "md"],
      },
    ],
  });
  if (!selection) return [];
  const paths = Array.isArray(selection) ? selection : [selection];
  return paths.map((path) => {
    const name = path.split(/[\\/]/).pop() ?? path;
    return { name, path, size: 0, kind: extensionOf(name) };
  });
}

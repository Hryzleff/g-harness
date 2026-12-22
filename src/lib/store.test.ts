import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  Attachment,
  Bootstrap,
  ChatMessage,
  LearningApplyReport,
  McpServer,
  ModelConnection,
  Project,
  ProjectContextBreakdown,
  PromptRecord,
  Session,
  Skill,
} from "./types";
import { defaultMaskingPolicy } from "./types";
import { getLocale, setLocale, type Locale } from "./i18n";
import { emptyRun } from "./session-runs";
import { handlePiEvent, handlePiEvents, useApp } from "./store";

const mocks = vi.hoisted(() => ({
  sendPrompt: vi.fn(),
  cancelGeneration: vi.fn(),
  createSession: vi.fn(),
  respondToolApproval: vi.fn(),
  getMessages: vi.fn(),
  listSideQuestions: vi.fn(),
  getSessionContextStats: vi.fn(),
  listSlashCommands: vi.fn(),
  listSessions: vi.fn(),
  listSkills: vi.fn(),
  listPrompts: vi.fn(),
  createPrompt: vi.fn(),
  updatePrompt: vi.fn(),
  deletePrompt: vi.fn(),
  importMcpJson: vi.fn(),
  deleteProject: vi.fn(),
  getProjectCustomizations: vi.fn(),
  toggleGlobalSkill: vi.fn(),
  toggleProjectSkill: vi.fn(),
  forkSkillToProject: vi.fn(),
  importSkillFile: vi.fn(),
  updateSkill: vi.fn(),
  deleteSkill: vi.fn(),
  toggleProjectRuleFile: vi.fn(),
  setProjectInheritGlobalRules: vi.fn(),
  updateProject: vi.fn(),
  renameSession: vi.fn(),
  togglePin: vi.fn(),
  deleteSession: vi.fn(),
  moveSessionToProject: vi.fn(),
  setGlobalRules: vi.fn(),
  setUiScale: vi.fn(),
  setUiLocale: vi.fn(),
  getContextPreview: vi.fn(),
  getBootstrap: vi.fn(),
  getPiStatus: vi.fn(),
  upsertModelConnection: vi.fn(),
  deleteModelConnection: vi.fn(),
  discoverProviderModels: vi.fn(),
  setDefaultModel: vi.fn(),
  applyLearningProposal: vi.fn(),
  onPiEvents: vi.fn(),
  onPreviewOpen: vi.fn(),
  openPreview: vi.fn(),
  openExternalUrl: vi.fn(),
  checkAppUpdate: vi.fn(),
  installAppUpdate: vi.fn(),
  restartApp: vi.fn(),
  onAppUpdateProgress: vi.fn(),
  describeAttachments: vi.fn(),
  clearSessionVault: vi.fn(),
  isOversizedImage: (file: Attachment) =>
    /\.(png|jpe?g|gif|webp|bmp)$/i.test(file.name) && file.size > 10 * 1024 * 1024,
  MAX_IMAGE_BYTES: 10 * 1024 * 1024,
}));

vi.mock("./api", () => mocks);

const sessionA: Session = {
  id: "a",
  title: "A",
  connectionId: "c1",
  modelId: "m1",
  thinkingLevel: "medium",
  executionMode: "smart",
  pinned: false,
  preview: "",
  mcpIds: [],
  projectId: null,
  messageCount: 0,
  createdAt: "2026-12-07T00:00:00.000Z",
  updatedAt: "2026-12-07T00:00:00.000Z",
};

const sessionB: Session = {
  ...sessionA,
  id: "b",
  title: "B",
};

function projectRow(overrides: Partial<Project> = {}): Project {
  return {
    id: "p1",
    name: "Project",
    description: "",
    folders: [],
    mcpIds: [],
    enabledSkillIds: [],
    rulesMarkdown: "",
    rulesTokenBudget: 0,
    customizationsTokenBudget: 0,
    inheritGlobalRules: true,
    disabledRuleFiles: [],
    defaultConnectionId: null,
    defaultModelId: null,
    defaultThinkingLevel: null,
    defaultExecutionMode: null,
    builtinOverrides: {},
    sortOrder: 0,
    chatCount: 0,
    createdAt: "2026-12-09T00:00:00.000Z",
    updatedAt: "2026-12-09T00:00:00.000Z",
    ...overrides,
  };
}

function skillRow(overrides: Partial<Skill> = {}): Skill {
  return {
    id: "global:review",
    slug: "review",
    name: "Review",
    description: "",
    instructions: "",
    scope: "global",
    projectId: null,
    tokenEstimate: 0,
    enabled: false,
    path: null,
    modifiedAt: null,
    ...overrides,
  };
}

function connectionRow(overrides: Partial<ModelConnection> = {}): ModelConnection {
  return {
    id: "c1",
    name: "Global",
    provider: "custom",
    protocol: "openai-completions",
    baseUrl: "http://localhost",
    apiKey: "",
    apiKeySet: false,
    models: ["m1"],
    defaultModelId: "m1",
    modelMetadata: {},
    createdAt: "2026-12-09T00:00:00.000Z",
    updatedAt: "2026-12-09T00:00:00.000Z",
    ...overrides,
  };
}

function bootstrapRow(overrides: Partial<Bootstrap> = {}): Bootstrap {
  return {
    sessions: [],
    templates: [],
    mcpServers: [],
    builtinTools: [],
    modelConnections: [connectionRow()],
    pi: { installed: false, mode: "blocked", detail: "" },
    activeConnectionId: "c1",
    activeModelId: "m1",
    btwModelId: "",
    fastModelSpec: "",
    oracleModelSpec: "",
    truncateHeadLines: 80,
    truncateTailLines: 120,
    warmSpare: false,
    userName: "",
    userRole: "",
    uiScale: 1,
    uiLocale: "en",
    projects: [],
    skills: [],
    globalRulesMarkdown: "",
    appliedProposals: {},
    dbPath: "",
    ...overrides,
  };
}

function mcpRow(overrides: Partial<McpServer> = {}): McpServer {
  return {
    id: "mcp-old",
    name: "Old",
    shortName: "old",
    description: "",
    transport: "stdio",
    endpoint: "node server.js",
    exposure: "direct",
    tools: [],
    args: [],
    enabled: true,
    requiresKey: false,
    status: "unknown",
    ...overrides,
  };
}

function promptRow(overrides: Partial<PromptRecord> = {}): PromptRecord {
  return {
    id: "prompt:global:deploy",
    name: "deploy",
    description: "",
    argumentHint: null,
    body: "Deploy",
    scope: "global",
    projectId: null,
    path: "C:/config/prompts/deploy.md",
    modifiedAt: null,
    ...overrides,
  };
}

function breakdown(projectId: string): ProjectContextBreakdown {
  const bar = () => ({ used: 0, budget: 0, percent: 0, items: [] });
  return {
    projectId,
    folders: [],
    rules: bar(),
    skills: bar(),
    mcpTools: bar(),
    other: bar(),
    discoveredFiles: [],
  };
}

function message(id: string, sessionId: string, overrides: Partial<ChatMessage> = {}): ChatMessage {
  return {
    id,
    sessionId,
    role: "assistant",
    content: "",
    thinking: null,
    toolCalls: [],
    timeline: [],
    steps: [],
    attachments: [],
    createdAt: "2026-12-07T00:00:00.000Z",
    status: "streaming",
    ...overrides,
  };
}

const approvalA = { approvalId: "ap-a", title: "Allow tool: bash", message: "ls" };
const approvalB = { approvalId: "ap-b", title: "Allow tool: bash", message: "pwd" };

beforeEach(() => {
  // The mocked module also exports plain values (MAX_IMAGE_BYTES) and predicates
  // (isOversizedImage), so only spies are reset.
  for (const value of Object.values(mocks)) {
    if (typeof (value as { mockReset?: unknown }).mockReset === "function") {
      (value as { mockReset: () => void }).mockReset();
    }
  }
  mocks.getMessages.mockResolvedValue({ messages: [], appliedProposals: {} });
  mocks.listSideQuestions.mockResolvedValue([]);
  mocks.getSessionContextStats.mockResolvedValue(null);
  mocks.listSlashCommands.mockResolvedValue([]);
  mocks.listSessions.mockResolvedValue([]);
  mocks.listSkills.mockResolvedValue([]);
  mocks.listPrompts.mockResolvedValue([]);
  mocks.getProjectCustomizations.mockResolvedValue(breakdown("p1"));
  mocks.getContextPreview.mockResolvedValue(null);
  mocks.onPreviewOpen.mockResolvedValue(() => {});
  setLocale("en");
  useApp.setState({
    runStates: {},
    activeSessionId: null,
    activeProjectId: null,
    sessions: [],
    messages: [],
    messagesBySession: {},
    loadingMessages: false,
    taskDrawerOpen: false,
    previewDrawerOpen: false,
    previewDrawerWide: false,
    previewItem: null,
    previewHistory: [],
    previewHistoryIndex: -1,
    draft: "",
    attachments: [],
    projects: [],
    skills: [],
    prompts: [],
    globalRules: "",
    appliedProposals: {},
    uiScale: 1,
    uiLocale: "en",
    appUpdate: {
      status: "idle",
      currentVersion: null,
      version: null,
      notes: null,
      pubDate: null,
      downloaded: 0,
      total: null,
      percent: null,
      error: null,
    },
  });
});

describe("per-session run state", () => {
  it("sending in one session is not blocked by another streaming session", () => {
    useApp.setState({
      runStates: { a: { ...emptyRun(), status: "streaming", active: true } },
    });
    const after = useApp.getState();
    expect(after.isSessionBusy("b")).toBe(false);
    expect(after.isSessionBusy("a")).toBe(true);
    expect(after.sessionStatus("a")).toBe("streaming");
    expect(after.sessionStatus("b")).toBe("idle");
  });

  it("surfaces a pending approval for its own session only", () => {
    useApp.setState({
      runStates: {
        a: {
          ...emptyRun(),
          status: "waiting-approval",
          active: true,
          approvals: [approvalA],
        },
      },
    });
    const after = useApp.getState();
    expect(after.currentApproval("a")).toEqual(approvalA);
    expect(after.currentApproval("b")).toBeNull();
    expect(after.isSessionBusy("b")).toBe(false);
  });

  it("actually sends in a second chat while another one streams", async () => {
    useApp.setState({
      sessions: [sessionB],
      activeSessionId: "b",
      activeConnectionId: "c1",
      activeModelId: "m1",
      draft: "hello",
      runStates: { a: { ...emptyRun(), status: "streaming", active: true } },
    });
    mocks.sendPrompt.mockResolvedValue({
      userMessage: {
        id: "u1",
        sessionId: "b",
        role: "user",
        content: "hello",
        thinking: null,
        toolCalls: [],
        attachments: [],
        createdAt: "2026-12-07T00:00:00.000Z",
        status: "done",
      },
      assistantMessageId: "a1",
      session: sessionB,
      mode: "manual",
    });

    await useApp.getState().send();

    expect(mocks.sendPrompt).toHaveBeenCalledWith("b", "hello", []);
    expect(useApp.getState().runStates.b.status).toBe("streaming");
    expect(useApp.getState().runStates.a.status).toBe("streaming");
    // The sent turn lands in that session's own transcript, and the visible
    // chat mirrors the same array.
    expect(useApp.getState().messagesBySession.b.map((item) => item.role)).toEqual([
      "user",
      "assistant",
    ]);
    expect(useApp.getState().messages).toBe(useApp.getState().messagesBySession.b);
  });
});

describe("approvals", () => {
  it("switching chats never resolves a pending approval", async () => {
    useApp.setState({
      runStates: {
        a: {
          ...emptyRun(),
          status: "waiting-approval",
          active: true,
          approvals: [approvalA],
        },
      },
    });

    await useApp.getState().selectSession("b");

    expect(mocks.respondToolApproval).not.toHaveBeenCalled();
    expect(useApp.getState().runStates.a.approvals).toHaveLength(1);
  });

  it("answers the approval of its own session and leaves the other one waiting", async () => {
    useApp.setState({
      runStates: {
        a: {
          ...emptyRun(),
          status: "waiting-approval",
          active: true,
          streamingMessageId: "m-a",
          approvals: [approvalA],
        },
        b: {
          ...emptyRun(),
          status: "waiting-approval",
          active: true,
          streamingMessageId: "m-b",
          approvals: [approvalB],
        },
      },
    });

    await useApp.getState().approveTool("a", "ap-a", true);

    expect(mocks.respondToolApproval).toHaveBeenCalledWith("a", "ap-a", true);
    const after = useApp.getState();
    expect(after.runStates.a.approvals).toHaveLength(0);
    expect(after.runStates.a.status).toBe("streaming");
    expect(after.runStates.b.approvals.map((item) => item.approvalId)).toEqual(["ap-b"]);
    expect(after.runStates.b.status).toBe("waiting-approval");
  });

  it("keeps waiting while another approval of the same run is still open", async () => {
    const second = { approvalId: "ap-a2", title: "Allow tool: edit", message: "w" };
    useApp.setState({
      runStates: {
        a: {
          ...emptyRun(),
          status: "waiting-approval",
          active: true,
          streamingMessageId: "m-a",
          approvals: [approvalA, second],
        },
      },
    });

    await useApp.getState().approveTool("a", "ap-a", false);

    expect(mocks.respondToolApproval).toHaveBeenCalledWith("a", "ap-a", false);
    const run = useApp.getState().runStates.a;
    expect(run.approvals.map((item) => item.approvalId)).toEqual(["ap-a2"]);
    expect(run.status).toBe("waiting-approval");
    expect(useApp.getState().currentApproval("a")).toEqual(second);
  });

  it("returns to idle when the approved run has no work left", async () => {
    useApp.setState({
      runStates: {
        a: { ...emptyRun(), status: "waiting-approval", approvals: [approvalA] },
      },
    });

    await useApp.getState().approveTool("a", "ap-a", true);

    expect(useApp.getState().sessionStatus("a")).toBe("idle");
    expect(useApp.getState().isSessionBusy("a")).toBe(false);
  });
});

describe("per-session transcripts", () => {
  it("keeps the streamed text of a background session", async () => {
    useApp.setState({
      runStates: {
        bg: { ...emptyRun(), status: "streaming", active: true, text: "partial answer" },
      },
    });

    await useApp.getState().selectSession("fg");
    expect(useApp.getState().bufferedText("bg")).toBe("partial answer");

    await useApp.getState().selectSession("bg");
    expect(useApp.getState().bufferedText("bg")).toBe("partial answer");
  });

  it("writes a background delta into its own transcript, never the visible one", () => {
    const visible = [message("m-a", "a", { content: "answer a" })];
    useApp.setState({
      sessions: [sessionA, sessionB],
      activeSessionId: "a",
      messages: visible,
      messagesBySession: {
        a: visible,
        b: [message("m-b", "b")],
      },
      runStates: {
        a: {
          ...emptyRun(),
          status: "streaming",
          active: true,
          text: "answer a",
          streamingMessageId: "m-a",
        },
        b: { ...emptyRun(), status: "streaming", active: true, text: "", streamingMessageId: "m-b" },
      },
    });

    handlePiEvent(
      { sessionId: "b", event: { type: "text_delta", delta: "partial" } },
      useApp.getState,
      useApp.setState,
    );

    const after = useApp.getState();
    expect(after.messages).toBe(visible);
    expect(after.messagesBySession.a).toBe(visible);
    expect(after.messagesBySession.b[0].content).toBe("partial");
    expect(after.bufferedText("b")).toBe("partial");
    expect(after.runStates.a.text).toBe("answer a");
  });

  it("a done in a background session does not clobber the active chat", () => {
    const visible = [message("m-a", "a", { content: "answer a" })];
    useApp.setState({
      sessions: [sessionA, sessionB],
      activeSessionId: "a",
      messages: visible,
      messagesBySession: {
        a: visible,
        b: [message("local-assistant-1", "b")],
      },
      runStates: {
        a: {
          ...emptyRun(),
          status: "streaming",
          active: true,
          text: "answer a",
          streamingMessageId: "m-a",
        },
        b: {
          ...emptyRun(),
          status: "streaming",
          active: true,
          text: "answer b",
          streamingMessageId: "local-assistant-1",
        },
      },
    });

    handlePiEvent(
      { sessionId: "b", event: { type: "done", messageId: "m-b", stopped: false } },
      useApp.getState,
      useApp.setState,
    );

    const after = useApp.getState();
    expect(after.messages).toBe(visible);
    expect(after.runStates.a.status).toBe("streaming");
    expect(after.runStates.a.text).toBe("answer a");
    expect(after.runStates.b.status).toBe("idle");
    expect(after.messagesBySession.b[0]).toMatchObject({
      id: "m-b",
      content: "answer b",
      status: "done",
    });
  });

  it("a background done adopts the authoritative masked row from sqlite", async () => {
    const visible = [message("m-a", "a", { content: "answer a" })];
    useApp.setState({
      sessions: [sessionA, sessionB],
      activeSessionId: "a",
      messages: visible,
      messagesBySession: {
        a: visible,
        b: [message("local-assistant-1", "b", { content: "raw password=hunter2" })],
      },
      runStates: {
        a: { ...emptyRun(), status: "streaming", active: true, text: "answer a", streamingMessageId: "m-a" },
        b: {
          ...emptyRun(),
          status: "streaming",
          active: true,
          text: "raw password=hunter2",
          streamingMessageId: "local-assistant-1",
        },
      },
    });
    // SQLite holds the masked, authoritative row for the finished turn.
    mocks.getMessages.mockResolvedValue({
      messages: [message("m-b", "b", { content: "password: ••••••", status: "done" })],
      appliedProposals: {},
    });

    handlePiEvent(
      { sessionId: "b", event: { type: "done", messageId: "m-b", stopped: false } },
      useApp.getState,
      useApp.setState,
    );
    await vi.waitFor(() => {
      expect(useApp.getState().messagesBySession.b).toEqual([
        expect.objectContaining({ id: "m-b", content: "password: ••••••" }),
      ]);
    });
    expect(useApp.getState().messagesBySession.a).toBe(visible);
  });

  it("shows a cached transcript at once and does not reload a live turn", async () => {
    const cached = [message("m-b", "b", { content: "settled" })];
    useApp.setState({
      sessions: [sessionA, sessionB],
      activeSessionId: "a",
      messages: [],
      messagesBySession: { a: [], b: cached },
      runStates: {
        b: { ...emptyRun(), status: "streaming", active: true, text: "in flight" },
      },
    });

    await useApp.getState().selectSession("b");

    const after = useApp.getState();
    expect(after.activeSessionId).toBe("b");
    expect(after.messages).toBe(cached);
    expect(after.loadingMessages).toBe(false);
    expect(mocks.getMessages).not.toHaveBeenCalled();
  });
});

describe("a mid-turn error does not end the turn", () => {
  it("keeps the rest of the answer when an error arrives mid-stream", () => {
    const transcript = [message("m-a", "a")];
    useApp.setState({
      sessions: [sessionA],
      activeSessionId: "a",
      messages: transcript,
      messagesBySession: { a: transcript },
      runStates: {
        a: {
          ...emptyRun(),
          status: "streaming",
          active: true,
          streamingMessageId: "m-a",
        },
      },
    });

    const dispatch = (event: Parameters<typeof handlePiEvent>[0]["event"]) =>
      handlePiEvent({ sessionId: "a", event }, useApp.getState, useApp.setState);

    dispatch({ type: "text_delta", delta: "first " });
    dispatch({ type: "error", message: "boom" });
    dispatch({ type: "text_delta", delta: "second" });
    dispatch({ type: "done", messageId: "m-a", stopped: false });

    const after = useApp.getState();
    const row = after.messagesBySession.a[0];
    expect(row.content).toBe("first second");
    expect(after.bufferedText("a")).toBe("first second");
    // The transcript still records that this turn hit an error...
    expect(row.error).toBe("boom");
    expect(row.status).toBe("error");
    // ...but the stream recovered (`text_delta` after `error`), so the sidebar
    // badge must not stay red until the next send.
    expect(after.sessionStatus("a")).toBe("idle");
    expect(after.runStates.a.lastError).toBeUndefined();
  });

  it("keeps the session busy so a second send cannot wipe the live turn", async () => {
    const transcript = [message("m-a", "a", { content: "partial" })];
    useApp.setState({
      sessions: [sessionA],
      activeSessionId: "a",
      activeConnectionId: "c1",
      activeModelId: "m1",
      messages: transcript,
      messagesBySession: { a: transcript },
      draft: "again",
      runStates: {
        a: {
          ...emptyRun(),
          status: "streaming",
          active: true,
          streamingMessageId: "m-a",
          text: "partial",
        },
      },
    });

    handlePiEvent(
      { sessionId: "a", event: { type: "error", message: "boom" } },
      useApp.getState,
      useApp.setState,
    );

    expect(useApp.getState().isSessionBusy("a")).toBe(true);

    await useApp.getState().send();

    expect(mocks.sendPrompt).not.toHaveBeenCalled();
    const run = useApp.getState().runStates.a;
    expect(run.text).toBe("partial");
    expect(run.streamingMessageId).toBe("m-a");
    expect(run.approvals).toEqual([]);
  });

  it("keeps a pending approval answerable after an error", () => {
    const transcript = [message("m-a", "a")];
    useApp.setState({
      sessions: [sessionA],
      activeSessionId: "a",
      messages: transcript,
      messagesBySession: { a: transcript },
      runStates: {
        a: {
          ...emptyRun(),
          status: "waiting-approval",
          active: true,
          streamingMessageId: "m-a",
          approvals: [approvalA],
        },
      },
    });

    handlePiEvent(
      { sessionId: "a", event: { type: "error", message: "boom" } },
      useApp.getState,
      useApp.setState,
    );

    const after = useApp.getState();
    expect(after.sessionStatus("a")).toBe("waiting-approval");
    expect(after.currentApproval("a")).toEqual(approvalA);
    expect(after.isSessionBusy("a")).toBe(true);
  });

  it("restores a pending approval when the answer cannot be delivered", async () => {
    const second = { approvalId: "ap-a2", title: "Allow tool: edit", message: "w" };
    useApp.setState({
      runStates: {
        a: {
          ...emptyRun(),
          status: "waiting-approval",
          active: true,
          streamingMessageId: "m-a",
          approvals: [approvalA, second],
        },
      },
    });
    mocks.respondToolApproval.mockRejectedValue(new Error("offline"));

    await useApp.getState().approveTool("a", "ap-a", true);

    const after = useApp.getState();
    expect(after.runStates.a.approvals.map((item) => item.approvalId)).toEqual(["ap-a", "ap-a2"]);
    expect(after.runStates.a.status).toBe("waiting-approval");
    expect(after.currentApproval("a")).toEqual(approvalA);
  });
});

describe("a failed approval cannot re-arm a settled turn", () => {
  it("leaves an already ended run settled", async () => {
    // A cancelled turn keeps its approval answerable, but `active` is already
    // false; a rejected answer must not put "waiting-approval" back on a run
    // that no longer exists and re-lock the composer.
    useApp.setState({
      runStates: {
        a: { ...emptyRun(), status: "idle", active: false, approvals: [approvalA] },
      },
    });
    mocks.respondToolApproval.mockRejectedValue(new Error("offline"));

    await useApp.getState().approveTool("a", "ap-a", true);

    const after = useApp.getState();
    expect(after.runStates.a.approvals).toEqual([]);
    expect(after.sessionStatus("a")).toBe("idle");
    expect(after.isSessionBusy("a")).toBe(false);
  });

  it("does not resurrect a turn that ended while the answer was in flight", async () => {
    useApp.setState({
      sessions: [sessionA],
      activeSessionId: "a",
      runStates: {
        a: {
          ...emptyRun(),
          status: "waiting-approval",
          active: true,
          streamingMessageId: "m-a",
          approvals: [approvalA],
        },
      },
    });
    let rejectAnswer: (error: Error) => void = () => {};
    mocks.respondToolApproval.mockImplementation(
      () =>
        new Promise((_resolve, reject) => {
          rejectAnswer = reject;
        }),
    );

    const pending = useApp.getState().approveTool("a", "ap-a", true);
    // pi closes the turn before the rejected answer gets back to the store.
    handlePiEvent(
      { sessionId: "a", event: { type: "done", messageId: "m-a", stopped: false } },
      useApp.getState,
      useApp.setState,
    );
    rejectAnswer(new Error("offline"));
    await pending;

    const after = useApp.getState();
    expect(after.runStates.a.approvals).toEqual([]);
    expect(after.sessionStatus("a")).toBe("idle");
    expect(after.isSessionBusy("a")).toBe(false);
  });
});

describe("opening a chat mid-turn", () => {
  it("shows a skeleton instead of an empty dialog when nothing is cached", async () => {
    useApp.setState({
      sessions: [sessionA, sessionB],
      activeSessionId: "a",
      messages: [],
      messagesBySession: {},
      runStates: {
        b: { ...emptyRun(), status: "streaming", active: true, streamingMessageId: "m-b" },
      },
    });

    await useApp.getState().selectSession("b");

    const after = useApp.getState();
    expect(after.activeSessionId).toBe("b");
    expect(after.messages).toEqual([]);
    // The live turn owns its transcript, so history is not reloaded; the empty
    // array must read as "loading", never as "this chat is empty".
    expect(after.loadingMessages).toBe(true);
    expect(mocks.getMessages).not.toHaveBeenCalled();
  });

  it("keeps a cached transcript visible and does not flag it as loading", async () => {
    const cached = [message("m-b", "b", { content: "settled" })];
    useApp.setState({
      sessions: [sessionA, sessionB],
      activeSessionId: "a",
      messages: [],
      messagesBySession: { b: cached },
      runStates: {
        b: { ...emptyRun(), status: "streaming", active: true, streamingMessageId: "m-b" },
      },
    });

    await useApp.getState().selectSession("b");

    const after = useApp.getState();
    expect(after.messages).toBe(cached);
    expect(after.loadingMessages).toBe(false);
  });
});

describe("approval safety", () => {
  it("leaves a background approval for the user instead of answering it", () => {
    useApp.setState({
      sessions: [sessionA, sessionB],
      activeSessionId: "a",
      messagesBySession: { b: [message("m-b", "b")] },
      runStates: {
        b: {
          ...emptyRun(),
          status: "streaming",
          active: true,
          streamingMessageId: "m-b",
        },
      },
    });

    handlePiEvent(
      {
        sessionId: "b",
        event: {
          type: "tool_approval_request",
          approvalId: "ap-b",
          title: "Allow tool: bash",
          message: "pwd",
        },
      },
      useApp.getState,
      useApp.setState,
    );

    expect(mocks.respondToolApproval).not.toHaveBeenCalled();
    const after = useApp.getState();
    expect(after.runStates.b.approvals).toEqual([approvalB]);
    expect(after.sessionStatus("b")).toBe("waiting-approval");
    expect(after.isSessionBusy("b")).toBe(true);
  });
});

describe("turn completion", () => {
  it("reloads a chat opened mid-turn when its turn ends", async () => {
    const transcript = [message("m-b", "b", { content: "live" })];
    useApp.setState({
      sessions: [sessionA, sessionB],
      activeSessionId: "b",
      messages: transcript,
      messagesBySession: { b: transcript },
      runStates: {
        b: {
          ...emptyRun(),
          status: "streaming",
          active: true,
          streamingMessageId: "m-b",
          text: "live",
        },
      },
    });
    mocks.getMessages.mockResolvedValue({
      messages: [
        {
          id: "u1",
          sessionId: "b",
          role: "user",
          content: "hello",
          thinking: null,
          toolCalls: [],
          attachments: [],
          createdAt: "2026-12-07T00:00:00.000Z",
          status: "done",
        },
        message("m-b", "b", { content: "live", status: "done" }),
      ],
      appliedProposals: {},
    });

    handlePiEvent(
      { sessionId: "b", event: { type: "done", messageId: "m-b", stopped: false } },
      useApp.getState,
      useApp.setState,
    );
    // The history read is fire-and-forget; let the mocked promises settle.
    await new Promise((resolve) => setTimeout(resolve, 0));

    expect(mocks.getMessages).toHaveBeenCalledWith("b");
    expect(mocks.listSideQuestions).toHaveBeenCalledWith("b");
    expect(useApp.getState().messagesBySession.b.map((item) => item.id)).toEqual(["u1", "m-b"]);
  });

  it("ignores a late event for a session the client does not know", () => {
    useApp.setState({ sessions: [sessionA], activeSessionId: null });

    handlePiEvent(
      { sessionId: "gone", event: { type: "text_delta", delta: "x" } },
      useApp.getState,
      useApp.setState,
    );

    expect(useApp.getState().runStates.gone).toBeUndefined();
    expect(useApp.getState().messagesBySession.gone).toBeUndefined();
  });
});

describe("a batched payload is replayed event by event", () => {
  it("applies every event of one batch to the session in order", () => {
    const transcript = [message("m-a", "a")];
    useApp.setState({
      sessions: [sessionA],
      activeSessionId: "a",
      messages: transcript,
      messagesBySession: { a: transcript },
      runStates: {
        a: {
          ...emptyRun(),
          status: "streaming",
          active: true,
          streamingMessageId: "m-a",
        },
      },
    });

    handlePiEvents(
      {
        sessionId: "a",
        events: [
          { type: "text_delta", delta: "bat" },
          { type: "text_delta", delta: "ched" },
          { type: "done", messageId: "m-a", stopped: false },
        ],
      },
      useApp.getState,
      useApp.setState,
    );

    const after = useApp.getState();
    expect(after.bufferedText("a")).toBe("batched");
    expect(after.messagesBySession.a[0].content).toBe("batched");
    expect(after.messagesBySession.a[0].status).toBe("done");
    expect(after.sessionStatus("a")).toBe("idle");
  });

  it("ignores a tool_execution_update without touching the run", () => {
    useApp.setState({
      sessions: [sessionA],
      activeSessionId: "a",
      runStates: {
        a: {
          ...emptyRun(),
          status: "streaming",
          active: true,
          streamingMessageId: null,
          text: "live",
        },
      },
    });

    handlePiEvents(
      {
        sessionId: "a",
        events: [{ type: "tool_execution_update", toolCallId: "c1", output: "partial" }],
      },
      useApp.getState,
      useApp.setState,
    );

    const run = useApp.getState().runStates.a;
    expect(run.text).toBe("live");
    expect(run.status).toBe("streaming");
  });
});

describe("hermetic skill, rules, and prompt state", () => {
  it("refreshes global skills from the unscoped list after a global toggle", async () => {
    const review = skillRow();
    const notes = skillRow({ id: "global:notes", slug: "notes", name: "Notes", enabled: true });
    useApp.setState({ skills: [review, notes] });
    mocks.toggleGlobalSkill.mockResolvedValue(undefined);
    mocks.listSkills.mockResolvedValue([{ ...review, enabled: true }, notes]);

    const toggled = await useApp.getState().toggleGlobalSkill("global:review", true);

    expect(toggled).toBe(true);
    expect(mocks.toggleGlobalSkill).toHaveBeenCalledWith("global:review", true);
    expect(mocks.listSkills).toHaveBeenCalledWith(undefined);
    expect(mocks.listSlashCommands).toHaveBeenCalledWith(null);
    expect(useApp.getState().skills).toEqual([{ ...review, enabled: true }, notes]);
  });

  it("refreshes the draft context when a global skill is toggled outside a chat", async () => {
    useApp.setState({ activeSessionId: null, activeProjectId: null, skills: [] });
    mocks.listSkills.mockResolvedValue([]);

    await useApp.getState().refreshGlobalSkills();

    expect(mocks.listSkills).toHaveBeenCalledWith(undefined);
    expect(mocks.getContextPreview).toHaveBeenCalledTimes(1);
  });

  it("returns false when a global toggle fails and leaves the list intact", async () => {
    const review = skillRow();
    useApp.setState({ skills: [review] });
    mocks.toggleGlobalSkill.mockRejectedValue(new Error("denied"));

    const toggled = await useApp.getState().toggleGlobalSkill("global:review", true);

    expect(toggled).toBe(false);
    expect(mocks.listSkills).not.toHaveBeenCalled();
    expect(useApp.getState().skills).toEqual([review]);
  });

  it("refreshes both the global and active-project skill lists", async () => {
    const review = skillRow();
    const local = skillRow({
      id: "project:p1:local",
      slug: "local",
      scope: "project",
      projectId: "p1",
    });
    useApp.setState({
      projects: [projectRow()],
      skills: [],
      activeProjectId: "p1",
      activeSessionId: "a",
    });
    mocks.listSkills.mockImplementation((projectId?: string | null) =>
      Promise.resolve(
        projectId
          ? [{ ...review, enabled: true }, local]
          : [{ ...review, enabled: true }],
      ),
    );

    await useApp.getState().refreshSkills();

    expect(mocks.listSkills).toHaveBeenCalledWith(undefined);
    expect(mocks.listSkills).toHaveBeenCalledWith("p1");
    const after = useApp.getState();
    expect(after.skills.find((item) => item.id === review.id)?.enabled).toBe(true);
    expect(after.skills.find((item) => item.id === local.id)).toEqual(local);
  });

  it("optimistically switches a project skill and reloads that project's list", async () => {
    const local = skillRow({
      id: "project:p1:local",
      slug: "local",
      scope: "project",
      projectId: "p1",
      enabled: true,
    });
    const review = skillRow({ enabled: true });
    useApp.setState({
      projects: [projectRow({ enabledSkillIds: [local.id, review.id] })],
      skills: [review, local],
      activeProjectId: "p1",
      activeSessionId: "a",
    });
    mocks.toggleProjectSkill.mockResolvedValue(undefined);
    mocks.getProjectCustomizations.mockResolvedValue(breakdown("p1"));
    mocks.listSkills.mockResolvedValue([
      { ...review, enabled: false },
      { ...local, enabled: false },
    ]);

    const toggled = await useApp.getState().toggleProjectSkill("p1", local.id, false);

    expect(toggled).toBe(true);
    expect(mocks.toggleProjectSkill).toHaveBeenCalledWith("p1", local.id, false);
    expect(mocks.listSkills).toHaveBeenCalledWith("p1");
    expect(mocks.getProjectCustomizations).toHaveBeenCalledWith("p1");
    expect(mocks.listSlashCommands).toHaveBeenCalledWith("p1");
    // The project list, not the optimistic local edit, is authoritative for
    // enablement.
    expect(useApp.getState().projects[0].enabledSkillIds).toEqual([]);
    // Global enablement comes only from the unscoped list, never from the
    // project view's per-project `enabled` flags.
    expect(useApp.getState().skills.find((item) => item.id === review.id)?.enabled).toBe(true);
    expect(useApp.getState().skills.find((item) => item.id === local.id)?.enabled).toBe(false);
  });

  it("derives the project's enabled skill ids from every scoped list row", async () => {
    const globalSkill = skillRow({ enabled: true });
    const projectSkill = skillRow({
      id: "project:p1:local",
      slug: "local",
      scope: "project",
      projectId: "p1",
      enabled: true,
    });
    const repoSkill = skillRow({
      id: "repo:p1",
      scope: "repo",
      projectId: "p1",
      enabled: false,
    });
    useApp.setState({
      projects: [projectRow({ enabledSkillIds: [] })],
      skills: [],
      activeProjectId: "p1",
      activeSessionId: "a",
    });
    mocks.getProjectCustomizations.mockResolvedValue(breakdown("p1"));
    mocks.listSkills.mockResolvedValue([globalSkill, projectSkill, repoSkill]);

    await useApp.getState().refreshProjectContext("p1");

    expect(useApp.getState().projects[0].enabledSkillIds).toEqual([
      globalSkill.id,
      projectSkill.id,
    ]);
  });

  it("returns false and rolls a failed project skill switch back", async () => {
    const local = skillRow({ id: "project:p1:local", scope: "project", projectId: "p1" });
    useApp.setState({
      projects: [projectRow({ enabledSkillIds: [] })],
      skills: [local],
      activeProjectId: "p1",
      activeSessionId: "a",
    });
    mocks.toggleProjectSkill.mockRejectedValue(new Error("denied"));

    const toggled = await useApp.getState().toggleProjectSkill("p1", local.id, true);

    expect(toggled).toBe(false);
    expect(mocks.toggleProjectSkill).toHaveBeenCalledWith("p1", local.id, true);
    expect(useApp.getState().projects[0].enabledSkillIds).toEqual([]);
  });

  it("stores global rules only after the write succeeds", async () => {
    mocks.setGlobalRules.mockResolvedValue(undefined);

    await useApp.getState().setGlobalRules("Be concise");

    expect(mocks.setGlobalRules).toHaveBeenCalledWith("Be concise");
    expect(useApp.getState().globalRules).toBe("Be concise");
  });

  it("refreshes the active project context and preview after a rules save", async () => {
    useApp.setState({ activeProjectId: "p1", globalRules: "" });
    mocks.setGlobalRules.mockResolvedValue(undefined);
    mocks.getProjectCustomizations.mockResolvedValue(breakdown("p1"));

    await useApp.getState().setGlobalRules("Be concise");

    expect(mocks.getProjectCustomizations).toHaveBeenCalledWith("p1");
    expect(mocks.listSkills).toHaveBeenCalledWith("p1");
    expect(mocks.getContextPreview).toHaveBeenCalled();
    expect(useApp.getState().globalRules).toBe("Be concise");
  });

  it("keeps repo rows belonging to other projects when refreshing context", async () => {
    const review = skillRow({ enabled: true });
    const p1Repo = skillRow({ id: "repo:p1", scope: "repo", projectId: "p1" });
    const p2Repo = skillRow({ id: "repo:p2", scope: "repo", projectId: "p2" });
    const p2Old = skillRow({
      id: "project:p2:old",
      slug: "old",
      scope: "project",
      projectId: "p2",
    });
    useApp.setState({
      projects: [projectRow(), projectRow({ id: "p2", name: "P2" })],
      skills: [review, p1Repo, p2Repo, p2Old],
      activeProjectId: "p2",
      activeSessionId: "a",
    });
    const p2New = skillRow({
      id: "project:p2:new",
      slug: "new",
      scope: "project",
      projectId: "p2",
    });
    mocks.listSkills.mockResolvedValue([{ ...review, enabled: false }, p2Repo, p2New]);

    await useApp.getState().refreshProjectContext("p2");

    const byId = new Map(useApp.getState().skills.map((skill) => [skill.id, skill]));
    expect(byId.get(p1Repo.id)).toEqual(p1Repo);
    expect(byId.get(p2New.id)).toEqual(p2New);
    expect(byId.has(p2Old.id)).toBe(false);
    // The project list's per-project global flag never overwrites global state.
    expect(byId.get(review.id)?.enabled).toBe(true);
  });

  it("saves a project profile through update_project and merges the result", async () => {
    const existing = projectRow();
    const updated = projectRow({
      inheritGlobalRules: false,
      disabledRuleFiles: ["C:/repo/.g-harness/rules/style.md"],
      defaultConnectionId: "c1",
      defaultModelId: "m1",
      defaultThinkingLevel: "high",
      defaultExecutionMode: "auto",
      builtinOverrides: { bash: false },
    });
    useApp.setState({ projects: [existing], activeProjectId: "p1", activeSessionId: "a" });
    mocks.updateProject.mockResolvedValue(updated);
    mocks.getProjectCustomizations.mockResolvedValue(breakdown("p1"));
    mocks.listSkills.mockResolvedValue([]);
    const input = {
      inheritGlobalRules: false,
      defaultThinkingLevel: "high",
      builtinOverrides: { bash: false },
    };

    await useApp.getState().saveProjectProfile("p1", input);

    expect(mocks.updateProject).toHaveBeenCalledWith("p1", input);
    expect(mocks.getProjectCustomizations).toHaveBeenCalledWith("p1");
    expect(mocks.listSkills).toHaveBeenCalledWith("p1");
    expect(useApp.getState().projects).toEqual([updated]);
  });

  it("forks a global skill into the project and reloads the scoped lists", async () => {
    const globalSkill = skillRow({ enabled: true });
    const forked = skillRow({
      id: "project:p1:review",
      slug: "review",
      scope: "project",
      projectId: "p1",
      enabled: true,
    });
    useApp.setState({
      projects: [projectRow({ enabledSkillIds: [globalSkill.id] })],
      skills: [globalSkill],
      activeProjectId: "p1",
    });
    mocks.forkSkillToProject.mockResolvedValue(forked);
    mocks.getProjectCustomizations.mockResolvedValue(breakdown("p1"));
    mocks.listSkills.mockResolvedValue([{ ...globalSkill, enabled: false }, forked]);

    await useApp.getState().forkProjectSkill("p1", globalSkill.id);

    expect(mocks.forkSkillToProject).toHaveBeenCalledWith(globalSkill.id, "p1");
    expect(mocks.getProjectCustomizations).toHaveBeenCalledWith("p1");
    expect(mocks.listSkills).toHaveBeenCalledWith("p1");
    expect(mocks.listSlashCommands).toHaveBeenCalledWith("p1");
    expect(useApp.getState().projects[0].enabledSkillIds).toEqual([forked.id]);
  });

  it("imports a SKILL.md into the project scope and reloads after the write", async () => {
    const imported = skillRow({
      id: "project:p1:imported",
      slug: "imported",
      scope: "project",
      projectId: "p1",
    });
    useApp.setState({ activeProjectId: "p1" });
    mocks.importSkillFile.mockResolvedValue(imported);

    await useApp.getState().importProjectSkill("p1", "C:/skills/SKILL.md", "imported");

    expect(mocks.importSkillFile).toHaveBeenCalledWith(
      { scope: "project", projectId: "p1" },
      "C:/skills/SKILL.md",
      "imported",
    );
    expect(mocks.getProjectCustomizations).toHaveBeenCalledWith("p1");
    expect(mocks.listSkills).toHaveBeenCalledWith("p1");
    expect(mocks.listSlashCommands).toHaveBeenCalledWith("p1");
  });

  it("updates a project skill through the store and rethrows failures", async () => {
    const updated = skillRow({
      id: "project:p1:local",
      slug: "local",
      scope: "project",
      projectId: "p1",
      name: "Updated",
    });
    const input = {
      skillId: updated.id,
      name: "Updated",
      description: "New description",
      instructions: "New body",
    };
    useApp.setState({ activeProjectId: "p1" });
    mocks.updateSkill.mockResolvedValue(updated);

    const saved = await useApp.getState().updateProjectSkill("p1", input);

    expect(mocks.updateSkill).toHaveBeenCalledWith(input);
    expect(saved).toEqual(updated);
    expect(mocks.listSkills).toHaveBeenCalledWith("p1");
    expect(mocks.listSlashCommands).toHaveBeenCalledWith("p1");

    mocks.updateSkill.mockRejectedValue(new Error("Update rejected"));
    await expect(useApp.getState().updateProjectSkill("p1", input)).rejects.toThrow(
      "Update rejected",
    );
  });

  it("deletes a project skill and drops it from the enabled ids", async () => {
    const local = skillRow({
      id: "project:p1:local",
      slug: "local",
      scope: "project",
      projectId: "p1",
      enabled: true,
    });
    useApp.setState({
      projects: [projectRow({ enabledSkillIds: [local.id] })],
      skills: [local],
      activeProjectId: "p1",
    });
    mocks.deleteSkill.mockResolvedValue(undefined);
    mocks.getProjectCustomizations.mockResolvedValue(breakdown("p1"));
    mocks.listSkills.mockResolvedValue([]);

    await useApp.getState().deleteProjectSkill("p1", local.id);

    expect(mocks.deleteSkill).toHaveBeenCalledWith(local.id);
    expect(useApp.getState().projects[0].enabledSkillIds).toEqual([]);
    expect(mocks.listSkills).toHaveBeenCalledWith("p1");
    expect(mocks.listSlashCommands).toHaveBeenCalledWith("p1");
  });

  it("toggles a project rule file with rollback on failure", async () => {
    const path = "C:/repo/.g-harness/rules/style.md";
    useApp.setState({
      projects: [projectRow()],
      activeProjectId: "p1",
    });
    mocks.toggleProjectRuleFile.mockResolvedValue(undefined);

    await useApp.getState().setProjectRuleFileEnabled("p1", path, false);

    expect(mocks.toggleProjectRuleFile).toHaveBeenCalledWith("p1", path, false);
    expect(useApp.getState().projects[0].disabledRuleFiles).toEqual([path]);
    expect(mocks.listSkills).toHaveBeenCalledWith("p1");

    await useApp.getState().setProjectRuleFileEnabled("p1", path, true);

    expect(mocks.toggleProjectRuleFile).toHaveBeenLastCalledWith("p1", path, true);
    expect(useApp.getState().projects[0].disabledRuleFiles).toEqual([]);

    mocks.toggleProjectRuleFile.mockRejectedValue(new Error("Rule rejected"));
    await expect(
      useApp.getState().setProjectRuleFileEnabled("p1", path, false),
    ).rejects.toThrow("Rule rejected");
    expect(useApp.getState().projects[0].disabledRuleFiles).toEqual([]);
  });

  it("toggles global rule inheritance with rollback on failure", async () => {
    useApp.setState({
      projects: [projectRow({ inheritGlobalRules: true })],
      activeProjectId: "p1",
    });
    mocks.setProjectInheritGlobalRules.mockResolvedValue(undefined);

    await useApp.getState().setProjectInheritGlobalRules("p1", false);

    expect(mocks.setProjectInheritGlobalRules).toHaveBeenCalledWith("p1", false);
    expect(useApp.getState().projects[0].inheritGlobalRules).toBe(false);
    expect(mocks.listSkills).toHaveBeenCalledWith("p1");

    mocks.setProjectInheritGlobalRules.mockRejectedValue(new Error("Inherit rejected"));
    await expect(useApp.getState().setProjectInheritGlobalRules("p1", true)).rejects.toThrow(
      "Inherit rejected",
    );
    expect(useApp.getState().projects[0].inheritGlobalRules).toBe(false);
  });

  it("rethrows profile save failures and leaves the project unchanged", async () => {
    const existing = projectRow({ defaultThinkingLevel: "low" });
    useApp.setState({ projects: [existing], activeProjectId: "p1" });
    mocks.updateProject.mockRejectedValue(new Error("Profile rejected"));

    await expect(
      useApp.getState().saveProjectProfile("p1", { defaultThinkingLevel: "high" }),
    ).rejects.toThrow("Profile rejected");

    expect(useApp.getState().projects).toEqual([existing]);
    expect(mocks.getProjectCustomizations).not.toHaveBeenCalled();
  });

  it("refreshes global and project prompt lists with the exact scope", async () => {
    const globalPrompt = promptRow();
    const projectPrompt = promptRow({
      id: "prompt:project:p1:deploy",
      scope: "project",
      projectId: "p1",
    });
    mocks.listPrompts.mockResolvedValue([globalPrompt]);

    await useApp.getState().refreshPrompts();
    expect(mocks.listPrompts).toHaveBeenLastCalledWith(null);
    expect(useApp.getState().prompts).toEqual([globalPrompt]);

    mocks.listPrompts.mockResolvedValue([globalPrompt, projectPrompt]);
    await useApp.getState().refreshPrompts("p1");
    expect(mocks.listPrompts).toHaveBeenLastCalledWith("p1");
    expect(useApp.getState().prompts).toEqual([globalPrompt, projectPrompt]);
  });

  it("refreshes prompts after a create and rethrows create failures", async () => {
    const created = promptRow({ id: "prompt:global:new", name: "new" });
    mocks.createPrompt.mockResolvedValue(created);
    mocks.listPrompts.mockResolvedValue([created]);

    await useApp.getState().createPrompt({
      scope: "global",
      slug: "new",
      description: "",
      argumentHint: null,
      body: "New",
    });

    expect(mocks.createPrompt).toHaveBeenCalledWith({
      scope: "global",
      slug: "new",
      description: "",
      argumentHint: null,
      body: "New",
    });
    expect(mocks.listPrompts).toHaveBeenCalledWith(null);
    expect(mocks.listSlashCommands).toHaveBeenCalledWith(null);
    expect(useApp.getState().prompts).toEqual([created]);

    mocks.createPrompt.mockRejectedValue(new Error("Prompt new already exists"));
    await expect(
      useApp.getState().createPrompt({
        scope: "global",
        slug: "new",
        description: "",
        argumentHint: null,
        body: "New",
      }),
    ).rejects.toThrow("Prompt new already exists");
    expect(useApp.getState().prompts).toEqual([created]);
  });

  it("rethrows prompt update and delete failures for inline display", async () => {
    const existing = promptRow();
    useApp.setState({ prompts: [existing] });
    mocks.updatePrompt.mockRejectedValue(new Error("Update rejected"));
    await expect(
      useApp.getState().updatePrompt({ promptId: existing.id, body: "changed" }),
    ).rejects.toThrow("Update rejected");

    mocks.deletePrompt.mockRejectedValue(new Error("Delete rejected"));
    await expect(useApp.getState().deletePrompt(existing.id)).rejects.toThrow(
      "Delete rejected",
    );

    expect(mocks.listPrompts).not.toHaveBeenCalled();
    expect(useApp.getState().prompts).toEqual([existing]);
  });
});

describe("project profile composer defaults", () => {
  it("applies project defaults on select and keeps them for a new chat", async () => {
    const project = projectRow({
      defaultConnectionId: "c2",
      defaultModelId: "m2",
      defaultThinkingLevel: "high",
      defaultExecutionMode: "auto",
    });
    useApp.setState({
      projects: [project],
      modelConnections: [
        connectionRow(),
        connectionRow({
          id: "c2",
          name: "Project",
          models: ["m2"],
          defaultModelId: "m2",
        }),
      ],
      defaultConnectionId: "c1",
      defaultModelId: "m1",
      activeConnectionId: "c1",
      activeModelId: "m1",
      thinkingLevel: "low",
      executionMode: "manual",
      servers: [],
    });

    await useApp.getState().selectProject("p1");

    expect(useApp.getState()).toMatchObject({
      activeProjectId: "p1",
      activeConnectionId: "c2",
      activeModelId: "m2",
      thinkingLevel: "high",
      executionMode: "auto",
    });

    useApp.getState().newChat();

    expect(useApp.getState()).toMatchObject({
      activeProjectId: "p1",
      activeConnectionId: "c2",
      activeModelId: "m2",
      thinkingLevel: "high",
      executionMode: "auto",
    });
  });

  it("opens an empty chat bound to the project from the sidebar `+`", async () => {
    useApp.setState({
      projects: [projectRow({ id: "p1", name: "Alpha" })],
      sessions: [sessionA],
      activeSessionId: sessionA.id,
      activeProjectId: null,
      messages: [{ id: "m1" } as ChatMessage],
      draft: "half-written ask",
      servers: [],
    });

    await useApp.getState().newChatInProject("p1");

    expect(useApp.getState()).toMatchObject({
      activeProjectId: "p1",
      activeSessionId: null,
      projectSettingsId: null,
      messages: [],
      draft: "",
    });
  });

  it("refuses a project id the sidebar no longer knows", async () => {
    useApp.setState({ projects: [], activeProjectId: null, activeSessionId: "a" });
    await useApp.getState().newChatInProject("gone");
    expect(useApp.getState()).toMatchObject({
      activeProjectId: null,
      activeSessionId: "a",
    });
  });

  it("renames a chat optimistically and restores the old title when the backend refuses", async () => {
    useApp.setState({ sessions: [sessionA] });
    mocks.renameSession.mockResolvedValueOnce(undefined);
    await expect(useApp.getState().renameSession("a", "  Weekly gaps ")).resolves.toBe(true);
    expect(useApp.getState().sessions[0].title).toBe("Weekly gaps");
    expect(mocks.renameSession).toHaveBeenCalledWith("a", "Weekly gaps");

    mocks.renameSession.mockRejectedValueOnce(new Error("db is locked"));
    await expect(useApp.getState().renameSession("a", "Renamed")).resolves.toBe(false);
    expect(useApp.getState().sessions[0].title).toBe("Weekly gaps");
  });

  it("seeds the empty composer from bootstrap project defaults in init", async () => {
    vi.resetModules();
    const fresh = (await import("./store")).useApp;
    mocks.getBootstrap.mockResolvedValue(
      bootstrapRow({
        projects: [
          projectRow({
            defaultConnectionId: "c2",
            defaultModelId: "m2",
            defaultThinkingLevel: "high",
            defaultExecutionMode: "auto",
          }),
        ],
        modelConnections: [
          connectionRow(),
          connectionRow({ id: "c2", name: "Project", models: ["m2"], defaultModelId: "m2" }),
        ],
      }),
    );
    mocks.onPiEvents.mockResolvedValue(() => {});

    await fresh.getState().init();

    expect(fresh.getState()).toMatchObject({
      activeProjectId: "p1",
      activeConnectionId: "c2",
      activeModelId: "m2",
      thinkingLevel: "high",
      executionMode: "auto",
    });
  });

  it("falls back to the global selection in init when project defaults are null", async () => {
    vi.resetModules();
    const fresh = (await import("./store")).useApp;
    mocks.getBootstrap.mockResolvedValue(bootstrapRow({ projects: [projectRow()] }));
    mocks.onPiEvents.mockResolvedValue(() => {});

    await fresh.getState().init();

    expect(fresh.getState()).toMatchObject({
      activeProjectId: "p1",
      activeConnectionId: "c1",
      activeModelId: "m1",
      thinkingLevel: "medium",
      executionMode: "smart",
    });
  });

  it("loads applied proposal state from bootstrap and records a new one", async () => {
    vi.resetModules();
    const fresh = (await import("./store")).useApp;
    const first: LearningApplyReport = { summary: "first", applied: 1, items: [] };
    const second: LearningApplyReport = { summary: "second", applied: 2, items: [] };
    mocks.getBootstrap.mockResolvedValue(
      bootstrapRow({ appliedProposals: { "message-1": first } }),
    );
    mocks.onPiEvents.mockResolvedValue(() => {});

    await fresh.getState().init();
    expect(fresh.getState().appliedProposals).toEqual({ "message-1": first });

    mocks.applyLearningProposal.mockResolvedValue(second);
    mocks.getBootstrap.mockResolvedValue(
      bootstrapRow({ appliedProposals: { "message-1": first, "message-2": second } }),
    );
    await fresh.getState().applyLearningProposal("session", "message-2", "{}");

    expect(mocks.applyLearningProposal).toHaveBeenCalledWith("session", "message-2", "{}");
    expect(fresh.getState().appliedProposals).toEqual({
      "message-1": first,
      "message-2": second,
    });
  });

  it("reseeds the empty composer when project settings switch projects", async () => {
    const project = projectRow({
      defaultConnectionId: "c2",
      defaultModelId: "m2",
      defaultThinkingLevel: "high",
      defaultExecutionMode: "auto",
    });
    useApp.setState({
      projects: [project],
      modelConnections: [
        connectionRow(),
        connectionRow({ id: "c2", name: "Project", models: ["m2"], defaultModelId: "m2" }),
      ],
      defaultConnectionId: "c1",
      defaultModelId: "m1",
      activeConnectionId: "c1",
      activeModelId: "m1",
      thinkingLevel: "low",
      executionMode: "manual",
      activeProjectId: null,
      activeSessionId: null,
      servers: [],
    });

    await useApp.getState().openProjectSettings("p1");

    expect(useApp.getState()).toMatchObject({
      activeProjectId: "p1",
      projectSettingsId: "p1",
      activeConnectionId: "c2",
      activeModelId: "m2",
      thinkingLevel: "high",
      executionMode: "auto",
    });
  });

  it("reseeds the empty composer after project settings close", () => {
    const project = projectRow({
      defaultConnectionId: "c2",
      defaultModelId: "m2",
      defaultThinkingLevel: "high",
      defaultExecutionMode: "auto",
    });
    useApp.setState({
      projects: [project],
      modelConnections: [
        connectionRow(),
        connectionRow({ id: "c2", name: "Project", models: ["m2"], defaultModelId: "m2" }),
      ],
      defaultConnectionId: "c1",
      defaultModelId: "m1",
      activeConnectionId: "c1",
      activeModelId: "m1",
      thinkingLevel: "low",
      executionMode: "manual",
      activeProjectId: "p1",
      projectSettingsId: "p1",
      activeSessionId: null,
    });

    useApp.getState().closeProjectSettings();

    expect(useApp.getState()).toMatchObject({
      activeProjectId: "p1",
      projectSettingsId: null,
      activeConnectionId: "c2",
      activeModelId: "m2",
      thinkingLevel: "high",
      executionMode: "auto",
    });
  });

  it("reseeds the empty composer after saving the active project profile", async () => {
    const updated = projectRow({
      defaultConnectionId: "c2",
      defaultModelId: "m2",
      defaultThinkingLevel: "high",
      defaultExecutionMode: "auto",
    });
    useApp.setState({
      projects: [projectRow()],
      modelConnections: [
        connectionRow(),
        connectionRow({ id: "c2", name: "Project", models: ["m2"], defaultModelId: "m2" }),
      ],
      defaultConnectionId: "c1",
      defaultModelId: "m1",
      activeConnectionId: "c1",
      activeModelId: "m1",
      thinkingLevel: "low",
      executionMode: "manual",
      activeProjectId: "p1",
      activeSessionId: null,
    });
    mocks.updateProject.mockResolvedValue(updated);

    await useApp.getState().saveProjectProfile("p1", {
      defaultThinkingLevel: "high",
    });

    expect(useApp.getState()).toMatchObject({
      activeConnectionId: "c2",
      activeModelId: "m2",
      thinkingLevel: "high",
      executionMode: "auto",
    });
  });

  it("keeps the composer mirroring an active session across project transitions", async () => {
    useApp.setState({
      projects: [projectRow()],
      modelConnections: [
        connectionRow(),
        connectionRow({ id: "c2", name: "Project", models: ["m2"], defaultModelId: "m2" }),
      ],
      defaultConnectionId: "c1",
      defaultModelId: "m1",
      activeConnectionId: "session-connection",
      activeModelId: "session-model",
      thinkingLevel: "low",
      executionMode: "manual",
      activeProjectId: "p1",
      activeSessionId: "a",
    });
    mocks.updateProject.mockResolvedValue(
      projectRow({
        defaultConnectionId: "c2",
        defaultModelId: "m2",
        defaultThinkingLevel: "high",
        defaultExecutionMode: "auto",
      }),
    );

    await useApp.getState().openProjectSettings("p1");
    await useApp.getState().saveProjectProfile("p1", { defaultThinkingLevel: "high" });
    useApp.getState().closeProjectSettings();

    expect(useApp.getState()).toMatchObject({
      activeConnectionId: "session-connection",
      activeModelId: "session-model",
      thinkingLevel: "low",
      executionMode: "manual",
    });
  });
});

describe("deleting a project resets the empty composer", () => {
  it("resets the composer to global no-project state when the active project is deleted", async () => {
    const project = projectRow({
      defaultConnectionId: "c2",
      defaultModelId: "m2",
      defaultThinkingLevel: "high",
      defaultExecutionMode: "auto",
      mcpIds: ["mcp-project"],
    });
    useApp.setState({
      projects: [project],
      modelConnections: [
        connectionRow(),
        connectionRow({ id: "c2", name: "Project", models: ["m2"], defaultModelId: "m2" }),
      ],
      servers: [mcpRow({ id: "mcp-global", enabled: true })],
      defaultConnectionId: "c1",
      defaultModelId: "m1",
      activeConnectionId: "c2",
      activeModelId: "m2",
      thinkingLevel: "high",
      executionMode: "auto",
      activeProjectId: "p1",
      activeSessionId: null,
      sessionMcp: ["mcp-project"],
      draft: "half-written",
      attachments: [{ name: "notes.md", path: "C:/notes.md", size: 10, kind: "file" }],
      messages: [message("m1", "a")],
    });
    mocks.deleteProject.mockResolvedValue(undefined);

    await useApp.getState().deleteProject("p1");

    expect(mocks.deleteProject).toHaveBeenCalledWith("p1");
    expect(useApp.getState()).toMatchObject({
      activeProjectId: null,
      activeSessionId: null,
      activeConnectionId: "c1",
      activeModelId: "m1",
      thinkingLevel: "medium",
      executionMode: "smart",
      sessionMcp: ["mcp-global"],
      draft: "",
      attachments: [],
      messages: [],
    });
    expect(mocks.listSlashCommands).toHaveBeenCalledWith(null);
  });

  it("leaves the composer untouched when a non-active project is deleted", async () => {
    useApp.setState({
      projects: [projectRow({ id: "p1" }), projectRow({ id: "p2" })],
      activeProjectId: "p2",
      activeSessionId: null,
      activeConnectionId: "c1",
      activeModelId: "m1",
      thinkingLevel: "low",
      executionMode: "manual",
      sessionMcp: ["mcp-keep"],
      draft: "keep me",
      attachments: [{ name: "notes.md", path: "C:/notes.md", size: 10, kind: "file" }],
      messages: [message("m1", "a")],
    });
    mocks.deleteProject.mockResolvedValue(undefined);

    await useApp.getState().deleteProject("p1");

    expect(useApp.getState()).toMatchObject({
      activeProjectId: "p2",
      activeSessionId: null,
      activeConnectionId: "c1",
      activeModelId: "m1",
      thinkingLevel: "low",
      executionMode: "manual",
      sessionMcp: ["mcp-keep"],
      draft: "keep me",
    });
    expect(useApp.getState().attachments).toHaveLength(1);
    expect(useApp.getState().messages).toHaveLength(1);
    expect(mocks.listSlashCommands).not.toHaveBeenCalled();
  });
});

describe("explicit MCP selection for a new chat", () => {
  it("sends an explicit empty list instead of falling back to project defaults", async () => {
    const project = projectRow({ mcpIds: ["mcp-project"] });
    useApp.setState({
      projects: [project],
      activeProjectId: "p1",
      activeSessionId: null,
      sessionMcp: [],
      activeConnectionId: "c1",
      activeModelId: "m1",
      thinkingLevel: "medium",
      executionMode: "smart",
      draft: "hello",
    });
    const created = { ...sessionA, id: "new", projectId: "p1", mcpIds: [] };
    mocks.createSession.mockResolvedValue(created);
    mocks.sendPrompt.mockResolvedValue({
      userMessage: message("u-new", "new", {
        role: "user",
        content: "hello",
        status: "done",
      }),
      assistantMessageId: "a-new",
      session: created,
      mode: "smart",
    });

    await useApp.getState().send();

    expect(mocks.createSession).toHaveBeenCalledWith(
      expect.objectContaining({ mcpIds: [], projectId: "p1" }),
    );
    expect(useApp.getState().sessionMcp).toEqual([]);
  });

  it("mirrors the created session's MCP ids into the composer", async () => {
    useApp.setState({
      projects: [projectRow()],
      activeProjectId: "p1",
      activeSessionId: null,
      sessionMcp: ["mcp-requested"],
      activeConnectionId: "c1",
      activeModelId: "m1",
      thinkingLevel: "medium",
      executionMode: "smart",
      draft: "hello",
    });
    const created = { ...sessionA, id: "new", projectId: "p1", mcpIds: [] };
    mocks.createSession.mockResolvedValue(created);
    mocks.sendPrompt.mockResolvedValue({
      userMessage: message("u-new", "new", {
        role: "user",
        content: "hello",
        status: "done",
      }),
      assistantMessageId: "a-new",
      session: created,
      mode: "smart",
    });

    await useApp.getState().send();

    expect(mocks.createSession).toHaveBeenCalledWith(
      expect.objectContaining({ mcpIds: ["mcp-requested"] }),
    );
    expect(useApp.getState().sessionMcp).toEqual([]);
  });
});

describe("MCP JSON import", () => {
  it("appends imported servers and reconciles existing ids", async () => {
    const existing = mcpRow();
    const updated = mcpRow({ name: "Updated" });
    const fresh = mcpRow({ id: "mcp-new", name: "New", shortName: "new" });
    useApp.setState({ servers: [existing] });
    mocks.importMcpJson.mockResolvedValue([updated, fresh]);

    const result = await useApp.getState().importMcpJson('{"mcpServers":{"x":{}}}');

    expect(mocks.importMcpJson).toHaveBeenCalledWith('{"mcpServers":{"x":{}}}');
    expect(result).toEqual([updated, fresh]);
    expect(useApp.getState().servers).toEqual([updated, fresh]);
  });

  it("keeps the exact backend error and leaves the list untouched", async () => {
    const existing = mcpRow();
    useApp.setState({ servers: [existing] });
    mocks.importMcpJson.mockRejectedValue(
      new Error("MCP server broken has neither url nor command"),
    );

    await expect(useApp.getState().importMcpJson("{}")).rejects.toThrow(
      "MCP server broken has neither url nor command",
    );
    expect(useApp.getState().servers).toEqual([existing]);
  });
});

describe("ui scale", () => {
  it("persists a valid scale and stores the value the backend returns", async () => {
    // The backend quantizes; its answer must win over the requested 1.1.
    mocks.setUiScale.mockResolvedValue(1.15);

    const saved = await useApp.getState().setUiScale(1.1);

    expect(saved).toBe(true);
    expect(mocks.setUiScale).toHaveBeenCalledWith(1.1);
    expect(useApp.getState().uiScale).toBe(1.15);
  });

  it("rejects out-of-range and between-step values without an API call", async () => {
    useApp.setState({ uiScale: 1.1 });

    for (const scale of [0.84, 1.36, 1.333]) {
      expect(await useApp.getState().setUiScale(scale)).toBe(false);
    }

    expect(mocks.setUiScale).not.toHaveBeenCalled();
    expect(useApp.getState().uiScale).toBe(1.1);
  });

  it("keeps the previous scale when the backend rejects the write", async () => {
    useApp.setState({ uiScale: 1.1 });
    mocks.setUiScale.mockRejectedValue(new Error("denied"));

    const saved = await useApp.getState().setUiScale(1.2);

    expect(saved).toBe(false);
    expect(mocks.setUiScale).toHaveBeenCalledWith(1.2);
    expect(useApp.getState().uiScale).toBe(1.1);
  });
});

describe("ui locale", () => {
  it("persists any supported locale and switches the active i18n locale", async () => {
    for (const locale of ["ru", "zh-CN", "fr", "de", "es-ES", "es-419"] as const) {
      mocks.setUiLocale.mockResolvedValue(locale);
      const saved = await useApp.getState().setUiLocale(locale);
      expect(saved).toBe(true);
      expect(mocks.setUiLocale).toHaveBeenCalledWith(locale);
      expect(useApp.getState().uiLocale).toBe(locale);
      expect(getLocale()).toBe(locale);
    }
  });

  it("rejects an unsupported locale without calling the backend", async () => {
    useApp.setState({ uiLocale: "en" });
    setLocale("en");

    const saved = await useApp.getState().setUiLocale("ja" as Locale);

    expect(saved).toBe(false);
    expect(mocks.setUiLocale).not.toHaveBeenCalled();
    expect(useApp.getState().uiLocale).toBe("en");
    expect(getLocale()).toBe("en");
  });

  it("keeps the previous locale when the backend rejects the write", async () => {
    useApp.setState({ uiLocale: "en" });
    setLocale("en");
    mocks.setUiLocale.mockRejectedValue(new Error("denied"));

    const saved = await useApp.getState().setUiLocale("ru");

    expect(saved).toBe(false);
    expect(mocks.setUiLocale).toHaveBeenCalledWith("ru");
    expect(useApp.getState().uiLocale).toBe("en");
    expect(getLocale()).toBe("en");
  });
});

describe("composer quotes and side question composer are independent", () => {
  beforeEach(() => {
    useApp.setState({ composerQuotes: [], sideQuestionComposer: null, draft: "" });
  });

  it("keeps main quotes untouched when opening a side question and vice versa", () => {
    useApp.getState().addComposerQuote("main snippet");
    useApp.getState().openSideQuestionComposer("side snippet");

    expect(useApp.getState().composerQuotes.map((q) => q.text)).toEqual(["main snippet"]);
    expect(useApp.getState().sideQuestionComposer?.quotes.map((q) => q.text)).toEqual([
      "side snippet",
    ]);

    useApp.getState().addComposerQuote("second main");
    expect(useApp.getState().composerQuotes.map((q) => q.text)).toEqual([
      "main snippet",
      "second main",
    ]);
    expect(useApp.getState().sideQuestionComposer?.quotes.map((q) => q.text)).toEqual([
      "side snippet",
    ]);

    useApp.getState().closeSideQuestionComposer();
    expect(useApp.getState().sideQuestionComposer).toBeNull();
    expect(useApp.getState().composerQuotes).toHaveLength(2);
  });
});

describe("files dropped onto the window", () => {
  const dropped = (name: string, size = 10): Attachment => ({
    name,
    path: `/drop/${name}`,
    size,
    kind: name.split(".").pop() ?? "",
  });

  beforeEach(() => {
    mocks.describeAttachments.mockReset();
  });

  it("attaches what the backend accepted and skips what it refused", async () => {
    mocks.describeAttachments.mockResolvedValue({
      accepted: [dropped("shot.png"), dropped("notes.md")],
      rejected: [{ path: "/drop/folder", reason: "only files can be attached" }],
    });

    await useApp.getState().attachPaths(["/drop/shot.png", "/drop/notes.md", "/drop/folder"]);

    expect(mocks.describeAttachments).toHaveBeenCalledWith([
      "/drop/shot.png",
      "/drop/notes.md",
      "/drop/folder",
    ]);
    expect(useApp.getState().attachments.map((file) => file.name)).toEqual([
      "shot.png",
      "notes.md",
    ]);
  });

  it("never attaches the same path twice", async () => {
    useApp.setState({ attachments: [dropped("shot.png")] });
    mocks.describeAttachments.mockResolvedValue({
      accepted: [dropped("shot.png"), dropped("new.png")],
      rejected: [],
    });

    await useApp.getState().attachPaths(["/drop/shot.png", "/drop/new.png"]);

    expect(useApp.getState().attachments.map((file) => file.path)).toEqual([
      "/drop/shot.png",
      "/drop/new.png",
    ]);
  });

  it("refuses an oversized image exactly like the paperclip does", async () => {
    mocks.describeAttachments.mockResolvedValue({
      accepted: [dropped("huge.png", 10 * 1024 * 1024 + 1), dropped("small.png")],
      rejected: [],
    });

    await useApp.getState().attachPaths(["/drop/huge.png", "/drop/small.png"]);

    expect(useApp.getState().attachments.map((file) => file.name)).toEqual(["small.png"]);
  });

  it("does not call the backend for an empty drop", async () => {
    await useApp.getState().attachPaths([]);

    expect(mocks.describeAttachments).not.toHaveBeenCalled();
  });

  it("keeps the draft attachments when the backend fails", async () => {
    useApp.setState({ attachments: [dropped("kept.png")] });
    mocks.describeAttachments.mockRejectedValue(new Error("backend down"));

    await useApp.getState().attachPaths(["/drop/x.png"]);

    expect(useApp.getState().attachments.map((file) => file.name)).toEqual(["kept.png"]);
  });
});

describe("pi status sync on model connection changes", () => {
  it("refreshes pi status after saving, updating default, discovering, and deleting connections", async () => {
    const saved = connectionRow({ id: "c-ollama", name: "Ollama Cloud" });
    const readyPi = {
      installed: true,
      mode: "rpc" as const,
      detail: "Agent engine is ready",
    };
    const blockedPi = {
      installed: true,
      mode: "blocked" as const,
      detail: "Model connection not found",
    };

    useApp.setState({
      modelConnections: [],
      activeConnectionId: "",
      activeModelId: "",
      defaultConnectionId: "",
      defaultModelId: "",
      activeSessionId: null,
      pi: blockedPi,
    });

    mocks.upsertModelConnection.mockResolvedValue(saved);
    mocks.getContextPreview.mockResolvedValue(null);
    mocks.getPiStatus.mockResolvedValue(readyPi);

    await useApp.getState().saveModelConnection({
      name: saved.name,
      provider: "ollama-cloud",
      protocol: "openai-completions",
      baseUrl: saved.baseUrl,
      models: saved.models,
    });
    await Promise.resolve();

    expect(mocks.getPiStatus).toHaveBeenCalledTimes(1);
    expect(useApp.getState().pi).toEqual(readyPi);

    mocks.setDefaultModel.mockResolvedValue(undefined);
    await useApp.getState().setDefaultModel(saved.id, "m1");
    await Promise.resolve();
    expect(mocks.getPiStatus).toHaveBeenCalledTimes(2);

    mocks.discoverProviderModels.mockResolvedValue(["m1", "m2"]);
    mocks.getBootstrap.mockResolvedValue(
      bootstrapRow({ modelConnections: [saved], pi: readyPi }),
    );
    await useApp.getState().discoverProviderModels(saved.id);
    expect(useApp.getState().pi).toEqual(readyPi);

    mocks.deleteModelConnection.mockResolvedValue(undefined);
    mocks.getPiStatus.mockResolvedValue(blockedPi);
    await useApp.getState().deleteModelConnection(saved.id);
    await Promise.resolve();

    expect(mocks.getPiStatus).toHaveBeenCalledTimes(3);
    expect(useApp.getState().pi).toEqual(blockedPi);
  });
});

describe("jumpToMessage from search", () => {
  it("switches to the target session, closes project settings, and sets pendingScrollMessageId", async () => {
    const targetMsg: ChatMessage = {
      id: "m-target",
      sessionId: sessionB.id,
      role: "assistant",
      content: "found me",
      thinking: "",
      status: "done",
      attachments: [],
      toolCalls: [],
      steps: [],
      timeline: [],
      createdAt: "2026-12-15T00:00:00.000Z",
    };

    useApp.setState({
      sessions: [sessionA, sessionB],
      activeSessionId: sessionA.id,
      projectSettingsId: "proj-1",
      messages: [],
      messagesBySession: {},
      pendingScrollMessageId: null,
    });
    mocks.getMessages.mockResolvedValue({ messages: [targetMsg], appliedProposals: {} });
    mocks.listSideQuestions.mockResolvedValue([]);
    mocks.getSessionContextStats.mockResolvedValue(null);
    mocks.listSlashCommands.mockResolvedValue([]);

    await useApp.getState().jumpToMessage(sessionB.id, "m-target");

    expect(useApp.getState().activeSessionId).toBe(sessionB.id);
    expect(useApp.getState().projectSettingsId).toBeNull();
    expect(useApp.getState().pendingScrollMessageId).toBe("m-target");
    expect(useApp.getState().messages.map((m) => m.id)).toEqual(["m-target"]);

    useApp.getState().clearPendingScrollMessage();
    expect(useApp.getState().pendingScrollMessageId).toBeNull();
  });
});

describe("app auto-updater", () => {
  it("silences errors on background checks but surfaces them on manual checks", async () => {
    mocks.checkAppUpdate.mockRejectedValue(new Error("offline"));

    await useApp.getState().checkAppUpdate({ silent: true });
    expect(useApp.getState().appUpdate.status).toBe("idle");
    expect(useApp.getState().appUpdate.error).toBeNull();

    await useApp.getState().checkAppUpdate({ silent: false });
    expect(useApp.getState().appUpdate.status).toBe("error");
    expect(useApp.getState().appUpdate.error).toBe("offline");
  });

  it("transitions available -> ready on install and restores available on install error", async () => {
    mocks.checkAppUpdate.mockResolvedValue({
      available: true,
      currentVersion: "0.2.0",
      version: "0.3.0",
      notes: "Signed release notes",
      pubDate: "2026-12-22T00:00:00Z",
    });

    await useApp.getState().checkAppUpdate({ silent: false });
    expect(useApp.getState().appUpdate).toMatchObject({
      status: "available",
      currentVersion: "0.2.0",
      version: "0.3.0",
      notes: "Signed release notes",
    });

    mocks.installAppUpdate.mockRejectedValueOnce(new Error("network drop"));
    await useApp.getState().installAppUpdate();
    expect(useApp.getState().appUpdate.status).toBe("available");
    expect(useApp.getState().appUpdate.error).toBe("network drop");

    mocks.installAppUpdate.mockResolvedValueOnce({
      available: true,
      currentVersion: "0.2.0",
      version: "0.3.0",
      notes: "Signed release notes",
    });
    await useApp.getState().installAppUpdate();
    expect(useApp.getState().appUpdate).toMatchObject({
      status: "ready",
      version: "0.3.0",
      percent: 100,
      error: null,
    });
  });

  it("refuses install and restart while any session turn or approval is active", async () => {
    useApp.setState({
      appUpdate: {
        status: "available",
        currentVersion: "0.2.0",
        version: "0.3.0",
        notes: null,
        pubDate: null,
        downloaded: 0,
        total: null,
        percent: null,
        error: null,
      },
      runStates: {
        a: { ...emptyRun(), status: "streaming", active: true },
      },
    });

    expect(useApp.getState().hasAnyBusySession()).toBe(true);
    await useApp.getState().installAppUpdate();
    expect(mocks.installAppUpdate).not.toHaveBeenCalled();

    useApp.setState({
      appUpdate: { ...useApp.getState().appUpdate, status: "ready" },
      runStates: {
        a: {
          ...emptyRun(),
          status: "waiting-approval",
          active: false,
          approvals: [approvalA],
        },
      },
    });
    expect(useApp.getState().hasAnyBusySession()).toBe(true);
    await useApp.getState().restartToApplyUpdate();
    expect(mocks.restartApp).not.toHaveBeenCalled();

    useApp.setState({ runStates: {} });
    mocks.restartApp.mockResolvedValue(undefined);
    await useApp.getState().restartToApplyUpdate();
    expect(mocks.restartApp).toHaveBeenCalledTimes(1);
  });
});

describe("session-scoped approvals, turn status, and preview drawer store", () => {
  it("forwards rememberScope and clears queued approvals sharing the same scope", async () => {
    mocks.respondToolApproval.mockResolvedValue(["ap-1", "ap-2"]);
    useApp.setState({
      runStates: {
        a: {
          ...emptyRun(),
          status: "waiting-approval",
          active: true,
          approvals: [
            { approvalId: "ap-1", title: "Allow tool: edit", message: "a.ts", scope: "writes" },
            { approvalId: "ap-2", title: "Allow tool: write", message: "b.ts", scope: "writes" },
            { approvalId: "ap-3", title: "Allow tool: bash", message: "npm test", scope: "bash" },
          ],
        },
      },
    });

    await useApp.getState().approveTool("a", "ap-1", true, true);
    expect(mocks.respondToolApproval).toHaveBeenCalledWith("a", "ap-1", true, true);
    expect(useApp.getState().runStates.a.approvals).toEqual([
      { approvalId: "ap-3", title: "Allow tool: bash", message: "npm test", scope: "bash" },
    ]);
    expect(useApp.getState().runStates.a.status).toBe("waiting-approval");
  });

  it("tracks transient turn_status and clears it on delta or done", () => {
    useApp.setState({ sessions: [sessionA] });
    handlePiEvent(
      { sessionId: "a", event: { type: "turn_status", status: "Retrying (1/3)…" } },
      useApp.getState,
      useApp.setState,
    );
    expect(useApp.getState().runStates.a?.turnStatus).toBe("Retrying (1/3)…");

    handlePiEvent(
      { sessionId: "a", event: { type: "text_delta", delta: "ok" } },
      useApp.getState,
      useApp.setState,
    );
    expect(useApp.getState().runStates.a?.turnStatus).toBeUndefined();
  });

  it("manages preview history, back/forward navigation, and mutual exclusion with TaskOutputDrawer", async () => {
    mocks.openPreview.mockResolvedValue({
      sessionId: "a",
      kind: "file",
      url: "http://127.0.0.1:43210/preview/tok/index.html",
      title: "index.html",
      filePath: "C:\\work\\index.html",
    });
    useApp.setState({ activeSessionId: "a", taskDrawerOpen: true });

    await useApp.getState().openPreviewTarget("index.html");
    expect(useApp.getState().previewDrawerOpen).toBe(true);
    expect(useApp.getState().taskDrawerOpen).toBe(false);
    expect(useApp.getState().previewItem?.title).toBe("index.html");

    useApp.getState().openInlineHtmlPreview("<h1>Demo</h1>", "Demo");
    expect(useApp.getState().previewItem?.kind).toBe("html");
    expect(useApp.getState().previewHistory).toHaveLength(2);
    expect(useApp.getState().previewHistoryIndex).toBe(1);

    useApp.getState().previewBack();
    expect(useApp.getState().previewItem?.title).toBe("index.html");
    expect(useApp.getState().previewHistoryIndex).toBe(0);

    useApp.getState().previewForward();
    expect(useApp.getState().previewItem?.title).toBe("Demo");
    expect(useApp.getState().previewHistoryIndex).toBe(1);
  });

  it("clears pending approvals on cancel, deduplicates preview history, supports attachment-only send, and cleans session state on remove/select", async () => {
    mocks.cancelGeneration.mockResolvedValue(undefined);
    useApp.setState({
      sessions: [sessionA, sessionB],
      activeSessionId: "a",
      taskDrawerOpen: true,
      openTaskId: "t-1",
      tasksBySession: { a: [] },
      bgTasksBySession: { a: [] },
      sessionVaults: { a: [] },
      checkpointsBySession: { a: [] },
      contextStats: {
        a: {
          sessionId: "a",
          usedTokens: 100,
          contextWindow: 128_000,
          percent: 1,
          compactionReserveTokens: 16_000,
          estimated: false,
          segments: [],
          topItems: [],
          usage: {
            inputTokens: 50,
            outputTokens: 50,
            cacheReadTokens: 0,
            cacheWriteTokens: 0,
            totalTokens: 100,
            compactionReserveTokens: 16_000,
            systemPromptTokens: 0,
            skillsTokens: 0,
            toolsTokens: 0,
            turns: 1,
            toolCalls: 0,
            updatedAt: "2026-12-22T00:00:00Z",
          },
        },
      },
      sideQuestions: { a: [] },
      runStates: {
        a: {
          ...emptyRun(),
          status: "waiting-approval",
          active: true,
          approvals: [approvalA],
          turnStatus: "Retrying (1/3)…",
        },
      },
    });

    await useApp.getState().cancel();
    expect(mocks.cancelGeneration).toHaveBeenCalledWith("a");
    expect(useApp.getState().runStates.a.approvals).toEqual([]);
    expect(useApp.getState().runStates.a.status).toBe("idle");
    expect(useApp.getState().runStates.a.turnStatus).toBeUndefined();

    // Consecutive identical preview opens deduplicate so Back moves to previous page.
    mocks.openPreview.mockResolvedValue({
      sessionId: "a",
      kind: "file",
      url: "http://127.0.0.1:43210/p/tok/m/index.html",
      title: "index.html",
      filePath: "C:\\work\\index.html",
    });
    await useApp.getState().openPreviewTarget("index.html");
    await useApp.getState().openPreviewTarget("index.html");
    expect(useApp.getState().previewHistory).toHaveLength(1);

    // Attachment-only send with empty draft invokes sendPrompt cleanly.
    const img: Attachment = {
      name: "shot.png",
      path: "C:\\work\\shot.png",
      size: 1024,
      kind: "image/png",
    };
    mocks.sendPrompt.mockResolvedValueOnce({
      session: sessionA,
      userMessage: message("u-img", "a", { role: "user", content: "", attachments: [img] }),
      assistantMessageId: "a-img",
    });
    useApp.setState({ draft: "", attachments: [img] });
    await useApp.getState().send();
    expect(mocks.sendPrompt).toHaveBeenCalledWith("a", "", [img]);

    // Switching sessions closes stale TaskOutputDrawer.
    useApp.setState({ taskDrawerOpen: true, openTaskId: "t-1" });
    await useApp.getState().selectSession("b");
    expect(useApp.getState().taskDrawerOpen).toBe(false);
    expect(useApp.getState().openTaskId).toBeNull();

    // Deleting a session cleans up its maps and preview if owned by it.
    mocks.deleteSession.mockResolvedValueOnce(undefined);
    await useApp.getState().removeSession("a");
    const after = useApp.getState();
    expect("a" in after.tasksBySession).toBe(false);
    expect("a" in after.bgTasksBySession).toBe(false);
    expect("a" in after.sessionVaults).toBe(false);
    expect("a" in after.checkpointsBySession).toBe(false);
    expect("a" in after.contextStats).toBe(false);
    expect("a" in after.sideQuestions).toBe(false);
    expect(after.previewDrawerOpen).toBe(false);
    expect(after.previewItem).toBeNull();
  });

  it("defaults enabledPacks to universal-financial and clears session vault", async () => {
    expect(defaultMaskingPolicy.enabledPacks).toEqual(["universal-financial"]);
    useApp.setState({
      sessionVaults: {
        a: [
          {
            sessionId: "a",
            token: "{{IBAN_1}}",
            original: "DE89 3704 0044 0532 0130 00",
            category: "IBAN",
            source: "dlp-pack",
            createdAt: "2026-12-22T00:00:00Z",
          },
        ],
      },
    });
    mocks.clearSessionVault.mockResolvedValueOnce([]);
    await useApp.getState().clearSessionVault("a");
    expect(mocks.clearSessionVault).toHaveBeenCalledWith("a");
    expect(useApp.getState().sessionVaults.a).toEqual([]);
  });
});

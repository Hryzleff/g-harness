import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ChatMessage, Session } from "./types";
import { emptyRun } from "./session-runs";
import { handlePiEvent, useApp } from "./store";

const mocks = vi.hoisted(() => ({
  sendPrompt: vi.fn(),
  respondToolApproval: vi.fn(),
  getMessages: vi.fn(),
  listSideQuestions: vi.fn(),
  getSessionContextStats: vi.fn(),
  listSlashCommands: vi.fn(),
  listSessions: vi.fn(),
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

function message(id: string, sessionId: string, overrides: Partial<ChatMessage> = {}): ChatMessage {
  return {
    id,
    sessionId,
    role: "assistant",
    content: "",
    thinking: null,
    toolCalls: [],
    attachments: [],
    createdAt: "2026-12-07T00:00:00.000Z",
    status: "streaming",
    ...overrides,
  };
}

const approvalA = { approvalId: "ap-a", title: "Allow tool: bash", message: "ls" };
const approvalB = { approvalId: "ap-b", title: "Allow tool: bash", message: "pwd" };

beforeEach(() => {
  for (const mock of Object.values(mocks)) mock.mockReset();
  mocks.getMessages.mockResolvedValue([]);
  mocks.listSideQuestions.mockResolvedValue([]);
  mocks.getSessionContextStats.mockResolvedValue(null);
  mocks.listSlashCommands.mockResolvedValue([]);
  mocks.listSessions.mockResolvedValue([]);
  useApp.setState({
    runStates: {},
    activeSessionId: null,
    sessions: [],
    messages: [],
    messagesBySession: {},
    loadingMessages: false,
    draft: "",
    attachments: [],
  });
});

describe("per-session run state", () => {
  it("sending in one session is not blocked by another streaming session", () => {
    const store = useApp.getState();
    store.setRunState("a", { ...emptyRun(), status: "streaming" });
    const after = useApp.getState();
    expect(after.isSessionBusy("b")).toBe(false);
    expect(after.isSessionBusy("a")).toBe(true);
    expect(after.sessionStatus("a")).toBe("streaming");
    expect(after.sessionStatus("b")).toBe("idle");
  });

  it("surfaces a pending approval for its own session only", () => {
    const store = useApp.getState();
    store.setRunState("a", {
      ...emptyRun(),
      status: "waiting-approval",
      approvals: [approvalA],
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
      runStates: { a: { ...emptyRun(), status: "streaming" } },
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
    useApp.getState().setRunState("a", {
      ...emptyRun(),
      status: "waiting-approval",
      approvals: [approvalA],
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
          streamingMessageId: "m-a",
          approvals: [approvalA],
        },
        b: {
          ...emptyRun(),
          status: "waiting-approval",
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
    useApp.getState().setRunState("a", {
      ...emptyRun(),
      status: "waiting-approval",
      streamingMessageId: "m-a",
      approvals: [approvalA, second],
    });

    await useApp.getState().approveTool("a", "ap-a", false);

    expect(mocks.respondToolApproval).toHaveBeenCalledWith("a", "ap-a", false);
    const run = useApp.getState().runStates.a;
    expect(run.approvals.map((item) => item.approvalId)).toEqual(["ap-a2"]);
    expect(run.status).toBe("waiting-approval");
    expect(useApp.getState().currentApproval("a")).toEqual(second);
  });

  it("returns to idle when the approved run has no work left", async () => {
    useApp.getState().setRunState("a", {
      ...emptyRun(),
      status: "waiting-approval",
      approvals: [approvalA],
    });

    await useApp.getState().approveTool("a", "ap-a", true);

    expect(useApp.getState().sessionStatus("a")).toBe("idle");
    expect(useApp.getState().isSessionBusy("a")).toBe(false);
  });
});

describe("per-session transcripts", () => {
  it("keeps the streamed text of a background session", async () => {
    useApp.getState().setRunState("bg", {
      ...emptyRun(),
      status: "streaming",
      text: "partial answer",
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
        a: { ...emptyRun(), status: "streaming", text: "answer a" },
        b: { ...emptyRun(), status: "streaming", text: "" },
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
        a: { ...emptyRun(), status: "streaming", text: "answer a", streamingMessageId: "m-a" },
        b: {
          ...emptyRun(),
          status: "streaming",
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

  it("shows a cached transcript at once and does not reload a live turn", async () => {
    const cached = [message("m-b", "b", { content: "settled" })];
    useApp.setState({
      sessions: [sessionA, sessionB],
      activeSessionId: "a",
      messages: [],
      messagesBySession: { a: [], b: cached },
      runStates: { b: { ...emptyRun(), status: "streaming", text: "in flight" } },
    });

    await useApp.getState().selectSession("b");

    const after = useApp.getState();
    expect(after.activeSessionId).toBe("b");
    expect(after.messages).toBe(cached);
    expect(after.loadingMessages).toBe(false);
    expect(mocks.getMessages).not.toHaveBeenCalled();
  });
});

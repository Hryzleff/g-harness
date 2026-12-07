import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Session } from "./types";
import { emptyRun } from "./session-runs";
import { useApp } from "./store";

const mocks = vi.hoisted(() => ({
  sendPrompt: vi.fn(),
  respondToolApproval: vi.fn(),
  getMessages: vi.fn(),
  listSideQuestions: vi.fn(),
  getSessionContextStats: vi.fn(),
  listSlashCommands: vi.fn(),
}));

vi.mock("./api", () => mocks);

const sessionB: Session = {
  id: "b",
  title: "B",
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

const approvalA = { approvalId: "ap-a", title: "Allow tool: bash", message: "ls" };
const approvalB = { approvalId: "ap-b", title: "Allow tool: bash", message: "pwd" };

beforeEach(() => {
  for (const mock of Object.values(mocks)) mock.mockReset();
  mocks.getMessages.mockResolvedValue([]);
  mocks.listSideQuestions.mockResolvedValue([]);
  mocks.getSessionContextStats.mockResolvedValue(null);
  mocks.listSlashCommands.mockResolvedValue([]);
  useApp.setState({
    runStates: {},
    activeSessionId: null,
    sessions: [],
    messages: [],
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

import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Session } from "./types";
import { emptyRun } from "./session-runs";
import { useApp } from "./store";

const { sendPrompt } = vi.hoisted(() => ({ sendPrompt: vi.fn() }));

vi.mock("./api", () => ({ sendPrompt }));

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

beforeEach(() => {
  sendPrompt.mockReset();
  useApp.setState({
    runStates: {},
    activeSessionId: null,
    sessions: [],
    messages: [],
    draft: "",
    attachments: [],
    streamingSessionId: null,
    pendingApproval: null,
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

  it("derives the global streaming marker from the active session only", () => {
    useApp.setState({ activeSessionId: "a" });
    const store = useApp.getState();
    store.setRunState("a", { ...emptyRun(), status: "streaming" });
    expect(useApp.getState().streamingSessionId).toBe("a");

    // A second session streaming in the background must not flip the marker.
    useApp.getState().setRunState("b", { ...emptyRun(), status: "streaming" });
    expect(useApp.getState().streamingSessionId).toBe("a");
    expect(useApp.getState().isSessionBusy("b")).toBe(true);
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
    sendPrompt.mockResolvedValue({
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

    expect(sendPrompt).toHaveBeenCalledWith("b", "hello", []);
    expect(useApp.getState().runStates.b.status).toBe("streaming");
    expect(useApp.getState().runStates.a.status).toBe("streaming");
  });
});

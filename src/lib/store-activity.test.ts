import { beforeEach, describe, expect, it, vi } from "vitest";
import { emptyRun } from "./session-runs";
import { handleBgTaskEvent, handlePiEvent, useApp } from "./store";
import type { ChatMessage, Session, ToolCall } from "./types";

const mocks = vi.hoisted(() => ({
  sendPrompt: vi.fn(),
  createSession: vi.fn(),
  respondToolApproval: vi.fn(),
  getMessages: vi.fn(),
  listSideQuestions: vi.fn(),
  getSessionContextStats: vi.fn(),
  listSlashCommands: vi.fn(),
  listSessions: vi.fn(),
  listSkills: vi.fn(),
  refreshGlobalSkills: vi.fn(),
  onPiEvents: vi.fn(),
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

function message(id: string, overrides: Partial<ChatMessage> = {}): ChatMessage {
  return {
    id,
    sessionId: "a",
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

function streaming(transcript: ChatMessage[]) {
  useApp.setState({
    sessions: [sessionA],
    activeSessionId: "a",
    messages: transcript,
    messagesBySession: { a: transcript },
    tasksBySession: {},
    openTaskId: null,
    taskDrawerOpen: false,
    taskDrawerWide: false,
    runStates: {
      a: {
        ...emptyRun(),
        status: "streaming",
        active: true,
        streamingMessageId: "m-a",
      },
    },
  });
}

const dispatch = (event: Parameters<typeof handlePiEvent>[0]["event"]) =>
  handlePiEvent({ sessionId: "a", event }, useApp.getState, useApp.setState);

beforeEach(() => {
  useApp.setState({ tasksBySession: {}, bgTasksBySession: {}, openTaskId: null, taskDrawerOpen: false });
});

describe("the activity chronology of one turn", () => {
  it("moves an intermediate segment into the timeline and keeps the answer alone", () => {
    streaming([message("m-a")]);

    dispatch({ type: "text_delta", delta: "I will look first." });
    dispatch({
      type: "segment_closed",
      kind: "intermediate",
      text: "I will look first.",
      afterTools: 0,
    });
    dispatch({ type: "text_delta", delta: "All good." });
    dispatch({ type: "segment_closed", kind: "final", text: "All good.", afterTools: 0 });

    const row = useApp.getState().messagesBySession.a[0];
    expect(row.content).toBe("All good.");
    expect(row.timeline).toEqual([{ kind: "note", text: "I will look first.", afterTools: 0 }]);
    expect(useApp.getState().bufferedText("a")).toBe("All good.");
  });

  it("drops the streamed step from the live buffer", () => {
    streaming([message("m-a")]);

    dispatch({ type: "text_delta", delta: "I will look first." });
    dispatch({
      type: "segment_closed",
      kind: "intermediate",
      text: "I will look first.",
      afterTools: 0,
    });

    expect(useApp.getState().bufferedText("a")).toBe("");
    expect(useApp.getState().messagesBySession.a[0].content).toBe("");
  });

  it("keeps one thinking block per step in its own row, without gluing", () => {
    streaming([message("m-a")]);

    dispatch({ type: "thinking_delta", delta: "first thought" });
    dispatch({
      type: "segment_closed",
      kind: "thought",
      text: "first thought",
      afterTools: 0,
      durationMs: 1200,
    });
    dispatch({
      type: "tool_call_start",
      toolCall: {
        id: "c1",
        serverId: "pi",
        serverName: "Built-in",
        toolName: "read",
        args: { path: "a.ts" },
        status: "running",
        createdAt: "2026-12-07T00:00:00.000Z",
      },
    });
    dispatch({ type: "thinking_delta", delta: "second thought" });
    dispatch({
      type: "segment_closed",
      kind: "thought",
      text: "second thought",
      afterTools: 1,
      durationMs: 3400,
    });

    const row = useApp.getState().messagesBySession.a[0];
    expect(row.timeline).toEqual([
      { kind: "thought", text: "first thought", afterTools: 0, durationMs: 1200 },
      { kind: "thought", text: "second thought", afterTools: 1, durationMs: 3400 },
    ]);
    expect(row.thinking).toBe("");
    expect(useApp.getState().runStates.a.thinking).toBe("");
  });

  it("drops the live thought from the buffer when its block closes", () => {
    streaming([message("m-a")]);

    dispatch({ type: "thinking_delta", delta: "step one" });
    dispatch({
      type: "segment_closed",
      kind: "thought",
      text: "step one",
      afterTools: 0,
      durationMs: 800,
    });
    dispatch({ type: "thinking_delta", delta: "step two" });

    const row = useApp.getState().messagesBySession.a[0];
    expect(row.thinking).toBe("step two");
    expect(row.timeline).toHaveLength(1);
    expect(useApp.getState().runStates.a.thinking).toBe("step two");
  });

  it("stores the checklist the model reported", () => {
    streaming([message("m-a")]);
    const steps = [
      { title: "Read the contract", status: "done" },
      { title: "Fix the bridge", status: "in_progress" },
    ];

    dispatch({ type: "steps_updated", steps });

    expect(useApp.getState().messagesBySession.a[0].steps).toEqual(steps);
  });
});

describe("the command tracker of one session", () => {
  const bash = (id: string): ToolCall => ({
    id,
    serverId: "pi",
    serverName: "Built-in",
    toolName: "bash",
    args: { command: 'cd "C:/p" && cargo test --lib' },
    status: "running",
    createdAt: "2026-12-07T00:00:00.000Z",
  });

  it("tracks a command from start to result with its live output", () => {
    streaming([message("m-a")]);

    dispatch({ type: "tool_call_start", toolCall: bash("c1") });
    dispatch({ type: "tool_execution_update", toolCallId: "c1", output: "running 3 tests\n" });
    dispatch({
      type: "tool_call_result",
      toolCallId: "c1",
      result: { kind: "text", columns: [], rows: [], rowCount: 0, text: "ok" },
      status: "success",
      durationMs: 1234,
    });

    const [task] = useApp.getState().tasksBySession.a;
    expect(task.title).toBe("cargo test --lib");
    expect(task.status).toBe("done");
    expect(task.durationMs).toBe(1234);
    expect(task.output).toBe("running 3 tests\n");
  });

  it("does not track a read call as a command", () => {
    streaming([message("m-a")]);

    dispatch({
      type: "tool_call_start",
      toolCall: { ...bash("c2"), toolName: "read", args: { path: "a.ts" } },
    });

    expect(useApp.getState().tasksBySession.a ?? []).toEqual([]);
  });

  it("opens a command of an earlier turn from the transcript", () => {
    const transcript = [
      message("m-a", {
        status: "done",
        toolCalls: [
          {
            ...bash("c3"),
            status: "success",
            durationMs: 900,
            result: { kind: "text", columns: [], rows: [], rowCount: 0, text: "finished" },
          },
        ],
      }),
    ];
    useApp.setState({
      sessions: [sessionA],
      messages: transcript,
      messagesBySession: { a: transcript },
    });

    useApp.getState().openTask("a", "c3");

    const [task] = useApp.getState().tasksBySession.a;
    expect(task.output).toBe("finished");
    expect(task.status).toBe("done");
    expect(useApp.getState().openTaskId).toBe("c3");
    expect(useApp.getState().taskDrawerOpen).toBe(true);
  });

  it("refuses to open an unknown command", () => {
    useApp.setState({ sessions: [sessionA], messages: [], messagesBySession: { a: [] } });

    useApp.getState().openTask("a", "missing");

    expect(useApp.getState().taskDrawerOpen).toBe(false);
    expect(useApp.getState().openTaskId).toBeNull();
  });

  it("closes and widens the drawer", () => {
    useApp.setState({ taskDrawerOpen: false, taskDrawerWide: false });
    useApp.getState().toggleTaskDrawerWide();
    expect(useApp.getState().taskDrawerWide).toBe(true);
    useApp.getState().closeTaskDrawer();
    expect(useApp.getState().taskDrawerOpen).toBe(false);
  });

  it("tracks real background tasks separately from foreground bash calls", () => {
    const apply = (event: Parameters<typeof handleBgTaskEvent>[0]) =>
      handleBgTaskEvent(event, useApp.getState, useApp.setState);

    apply({
      type: "started",
      sessionId: "a",
      task: {
        id: "bg-1234",
        sessionId: "a",
        title: "Dev server",
        command: "npm run dev",
        status: "running",
        output: "",
        startedAt: 1000,
        pid: 4242,
      },
    });
    apply({ type: "output", sessionId: "a", taskId: "bg-1234", chunk: "listening on 5173\n" });
    apply({
      type: "exited",
      sessionId: "a",
      taskId: "bg-1234",
      status: "done",
      durationMs: 2500,
      exitCode: 0,
    });

    const bgList = useApp.getState().bgTasksBySession.a;
    expect(bgList).toHaveLength(1);
    expect(bgList[0].isBackground).toBe(true);
    expect(bgList[0].title).toBe("Dev server");
    expect(bgList[0].output).toBe("listening on 5173\n");
    expect(bgList[0].status).toBe("done");
    expect(bgList[0].durationMs).toBe(2500);
    expect(useApp.getState().tasksBySession.a ?? []).toHaveLength(0);

    useApp.getState().openTask("a", "bg-1234");
    expect(useApp.getState().openTaskId).toBe("bg-1234");
    expect(useApp.getState().taskDrawerOpen).toBe(true);
  });
});

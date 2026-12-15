import { afterEach, describe, expect, it } from "vitest";
import {
  activityItems,
  currentActionLabel,
  formatDuration,
  isTaskTool,
  liveActivityLabel,
  summarizeActivity,
  toolServerLabel,
} from "./activity";
import { setLocale } from "./i18n";
import type { ChatMessage, ToolCall } from "./types";

afterEach(() => {
  setLocale("en");
});

function call(overrides: Partial<ToolCall> = {}): ToolCall {
  return {
    id: "c1",
    serverId: "pi",
    serverName: "Built-in",
    toolName: "bash",
    args: { command: 'cd "C:/p" && cargo test --lib' },
    status: "success",
    durationMs: 1000,
    createdAt: "2026-02-14T10:00:00.000Z",
    ...overrides,
  };
}

function message(overrides: Partial<ChatMessage> = {}): ChatMessage {
  return {
    id: "m1",
    sessionId: "s1",
    role: "assistant",
    content: "Final answer.",
    toolCalls: [],
    timeline: [],
    steps: [],
    attachments: [],
    createdAt: "2026-02-14T10:00:00.000Z",
    status: "done",
    ...overrides,
  };
}

describe("activityItems", () => {
  it("interleaves a note before the call it introduced", () => {
    const items = activityItems(
      [{ kind: "note", text: "Let me look first.", afterTools: 0 }],
      [call()],
    );
    expect(items.map((item) => item.kind)).toEqual(["note", "tool"]);
  });

  it("keeps a note after the calls it followed", () => {
    const items = activityItems(
      [
        { kind: "note", text: "First.", afterTools: 1 },
        { kind: "note", text: "Second.", afterTools: 2 },
      ],
      [call({ id: "c1" }), call({ id: "c2" })],
    );
    expect(items.map((item) => (item.kind === "tool" ? item.call.id : item.text))).toEqual([
      "c1",
      "First.",
      "c2",
      "Second.",
    ]);
  });

  it("drops an empty note and survives a message without a timeline", () => {
    expect(
      activityItems([{ kind: "note", text: "   ", afterTools: 0 }], [call()]),
    ).toHaveLength(1);
    expect(activityItems([], [call(), call({ id: "c2" })])).toHaveLength(2);
  });

  it("puts a note that outlived every call at the end", () => {
    const items = activityItems([{ kind: "note", text: "Late.", afterTools: 9 }], [call()]);
    expect(items.map((item) => item.kind)).toEqual(["tool", "note"]);
  });

  it("keeps every thought in its own chronological position", () => {
    const items = activityItems(
      [
        { kind: "thought", text: "Look at the bridge.", afterTools: 0, durationMs: 1_200 },
        { kind: "note", text: "I will read it.", afterTools: 0 },
        { kind: "thought", text: "Now the tests.", afterTools: 1, durationMs: 3_400 },
      ],
      [call({ id: "c1" }), call({ id: "c2" })],
    );

    expect(
      items.map((item) =>
        item.kind === "tool"
          ? item.call.id
          : item.kind === "thought"
            ? `thought:${item.text}`
            : `note:${item.text}`,
      ),
    ).toEqual([
      "thought:Look at the bridge.",
      "note:I will read it.",
      "c1",
      "thought:Now the tests.",
      "c2",
    ]);
    const [first] = items;
    expect(first.kind === "thought" && first.durationMs).toBe(1_200);
  });
});

describe("summarizeActivity", () => {
  it("counts actions, groups and errors for the collapsed line", () => {
    const summary = summarizeActivity(
      message({
        toolCalls: [
          call({ id: "c1", durationMs: 20_000 }),
          call({ id: "c2", durationMs: 20_000 }),
          call({ id: "c3", toolName: "read", args: { path: "a.ts" }, durationMs: 0 }),
          call({ id: "c4", toolName: "bash", status: "error", durationMs: 2000 }),
        ],
      }),
    );
    expect(summary).not.toBeNull();
    expect(summary!.actions).toBe(4);
    expect(summary!.groups).toEqual([
      { label: "bash", count: 3 },
      { label: "read", count: 1 },
    ]);
    expect(summary!.errors).toBe(1);
    expect(summary!.running).toBe(false);
    expect(summary!.label).toBe("4 actions · 3 bash, 1 read · 1 error · 42.0s");
  });

  it("localizes summary, plurals, and duration for Russian locale", () => {
    setLocale("ru");
    const summary = summarizeActivity(
      message({
        toolCalls: [
          call({ id: "c1", durationMs: 20_000 }),
          call({ id: "c2", durationMs: 20_000 }),
          call({ id: "c3", toolName: "read", args: { path: "a.ts" }, durationMs: 0 }),
          call({ id: "c4", toolName: "grep", args: { pattern: "x" }, durationMs: 0 }),
          call({ id: "c5", toolName: "bash", status: "error", durationMs: 2000 }),
        ],
      }),
    );
    expect(summary).not.toBeNull();
    expect(summary!.groups).toEqual([
      { label: "bash", count: 3 },
      { label: "чтения", count: 2 },
    ]);
    expect(summary!.label).toBe("5 действий · 3 bash, 2 чтения · 1 ошибка · 42.0 с");
    expect(formatDuration(12)).toBe("12 мс");
    expect(formatDuration(65_000)).toBe("1 мин 5 с");
  });

  it("counts notes as steps and reports a live run", () => {
    const summary = summarizeActivity(
      message({
        toolCalls: [call({ status: "running" })],
        timeline: [{ kind: "note", text: "Checking.", afterTools: 0 }],
      }),
    );
    expect(summary!.steps).toBe(2);
    expect(summary!.running).toBe(true);
  });

  it("does not count thoughts as steps", () => {
    const summary = summarizeActivity(
      message({
        toolCalls: [call()],
        timeline: [
          { kind: "thought", text: "Thinking it over.", afterTools: 0, durationMs: 900 },
        ],
      }),
    );

    expect(summary!.steps).toBe(1);
    expect(summary!.label).toBe("1 action · 1 bash · 1.0s");
  });

  it("says nothing about a turn that only thought", () => {
    expect(
      summarizeActivity(
        message({
          timeline: [{ kind: "thought", text: "Hmm.", afterTools: 0, durationMs: 100 }],
        }),
      ),
    ).toBeNull();
  });

  it("says nothing about a message that did nothing", () => {
    expect(summarizeActivity(message())).toBeNull();
  });
});

describe("the live one-liner", () => {
  it("names the running call and its command", () => {
    expect(currentActionLabel(message({ toolCalls: [call({ status: "running" })] }))).toBe(
      "bash: cargo test --lib",
    );
  });

  it("returns null once all calls have settled or on an empty turn", () => {
    expect(currentActionLabel(message({ toolCalls: [call()] }))).toBeNull();
    expect(currentActionLabel(message())).toBeNull();
  });

  it("prefers running tool, then live thinking, then preparing response", () => {
    expect(
      liveActivityLabel(
        message({
          toolCalls: [call({ status: "running" })],
          thinking: "Planning...",
        }),
      ),
    ).toBe("bash: cargo test --lib");

    expect(
      liveActivityLabel(
        message({
          toolCalls: [call({ status: "success" })],
          thinking: "State 3: rotate...",
        }),
      ),
    ).toBe("Thinking");

    expect(
      liveActivityLabel(
        message({
          toolCalls: [call({ status: "success" })],
          thinking: "",
        }),
      ),
    ).toBe("Preparing response");

    expect(
      liveActivityLabel(
        message({
          toolCalls: [call({ status: "success" })],
          thinking: "Проверяю шаг",
        }),
        "ru",
      ),
    ).toBe("Размышление");
  });
});

describe("isTaskTool", () => {
  it("sends bash, codemode and MCP calls to the task drawer", () => {
    expect(isTaskTool(call())).toBe(true);
    expect(isTaskTool(call({ toolName: "codemode" }))).toBe(true);
    expect(isTaskTool(call({ toolName: "query", serverId: "db" }))).toBe(true);
    expect(isTaskTool(call({ toolName: "read" }))).toBe(false);
  });
});

describe("toolServerLabel and formatDuration", () => {
  it("formats durations for English default locale", () => {
    expect(formatDuration(12)).toBe("12 ms");
    expect(formatDuration(3_400)).toBe("3.4s");
    expect(formatDuration(125_000)).toBe("2m 5s");
  });

  it("localizes built-in tool server labels and preserves MCP names", () => {
    expect(toolServerLabel(call({ serverId: "pi", serverName: "Built-in" }))).toBe("Built-in");
    expect(toolServerLabel(call({ serverId: "other", serverName: "pi · built-in tool" }))).toBe(
      "Built-in",
    );
    expect(toolServerLabel(call({ serverId: "db", serverName: "Postgres" }))).toBe("Postgres");

    setLocale("ru");
    expect(toolServerLabel(call({ serverId: "pi", serverName: "Built-in" }))).toBe("Встроенный");
    expect(toolServerLabel(call({ serverId: "db", serverName: "Postgres" }))).toBe("Postgres");
  });
});

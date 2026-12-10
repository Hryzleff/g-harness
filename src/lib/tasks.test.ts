import { describe, expect, it } from "vitest";
import {
  TASK_OUTPUT_LIMIT,
  appendTaskOutput,
  resultTextOf,
  runningCount,
  settleTask,
  taskOf,
} from "./tasks";
import type { ToolCall } from "./types";

function call(overrides: Partial<ToolCall> = {}): ToolCall {
  return {
    id: "c1",
    serverId: "pi",
    serverName: "pi · built-in tool",
    toolName: "bash",
    args: { command: 'cd "C:/p" && npm.cmd test' },
    status: "running",
    createdAt: "2026-02-14T10:00:00.000Z",
    ...overrides,
  };
}

describe("taskOf", () => {
  it("takes the cleaned command as the title and the payload", () => {
    const task = taskOf(call(), 1_000);
    expect(task.title).toBe("npm.cmd test");
    expect(task.command).toBe("npm.cmd test");
    expect(task.status).toBe("running");
    expect(task.output).toBe("");
    expect(task.startedAt).toBe(1_000);
  });

  it("maps a settled call to its status and duration", () => {
    expect(taskOf(call({ status: "success", durationMs: 12 })).status).toBe("done");
    expect(taskOf(call({ status: "error", durationMs: 12 })).status).toBe("error");
    expect(taskOf(call({ status: "success", durationMs: 12 })).durationMs).toBe(12);
  });

  it("has a title even for a call without a payload", () => {
    const task = taskOf(call({ toolName: "read", args: { path: "a.ts" } }));
    expect(task.title).toBe("a.ts");
    expect(task.command).toBe("a.ts");
  });
});

describe("appendTaskOutput", () => {
  it("appends a chunk and ignores an empty one", () => {
    const task = taskOf(call());
    expect(appendTaskOutput(task, "line 1\n").output).toBe("line 1\n");
    expect(appendTaskOutput(task, "")).toBe(task);
  });

  it("does not append the repeated partial result twice", () => {
    let task = taskOf(call());
    task = appendTaskOutput(task, "first\n");
    const repeated = appendTaskOutput(task, "first\n");
    expect(repeated.output).toBe("first\n");
  });

  it("keeps the newest bytes when the buffer is full", () => {
    let task = taskOf(call());
    task = appendTaskOutput(task, "x".repeat(TASK_OUTPUT_LIMIT));
    task = appendTaskOutput(task, "tail");
    expect(task.output.length).toBe(TASK_OUTPUT_LIMIT);
    expect(task.output.endsWith("tail")).toBe(true);
  });
});

describe("settleTask", () => {
  it("keeps the watched stream over the settled result", () => {
    const task = settleTask(appendTaskOutput(taskOf(call()), "live\n"), "done", 42, "settled");
    expect(task.output).toBe("live\n");
    expect(task.status).toBe("done");
    expect(task.durationMs).toBe(42);
  });

  it("uses the result text when nothing streamed", () => {
    const task = settleTask(taskOf(call()), "error", 7, "boom");
    expect(task.output).toBe("boom");
    expect(task.status).toBe("error");
  });

  it("counts what is still running", () => {
    const running = taskOf(call());
    const done = settleTask(taskOf(call({ id: "c2" })), "done", 1, null);
    expect(runningCount([running, done])).toBe(1);
    expect(runningCount([])).toBe(0);
  });
});

describe("resultTextOf", () => {
  it("reads the text of a settled result only", () => {
    expect(resultTextOf(call())).toBeNull();
    expect(
      resultTextOf(
        call({
          result: { kind: "text", columns: [], rows: [], rowCount: 0, text: "out" },
        }),
      ),
    ).toBe("out");
  });
});

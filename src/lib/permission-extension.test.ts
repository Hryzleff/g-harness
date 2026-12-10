import { describe, expect, it } from "vitest";
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
import extension, {
  CHECKLIST_REMINDER,
  CHECKLIST_REMINDER_AFTER_CALLS,
  looksLikeShellEscape,
} from "../../src-tauri/src/permission_extension.ts";

describe("bash escape guard", () => {
  it("allows loopback and public URLs", () => {
    expect(looksLikeShellEscape("curl http://127.0.0.1:8000/v1/models")).toBeNull();
    expect(looksLikeShellEscape("curl https://example.com")).toBeNull();
    expect(looksLikeShellEscape("echo file:///tmp/report")).toBeNull();
  });

  it("blocks parent traversal", () => {
    expect(looksLikeShellEscape("cat ../agent/mcp.json")).toBe("parent-directory traversal");
    expect(looksLikeShellEscape("cd ..")).toBe("parent-directory traversal");
    expect(looksLikeShellEscape("cat '..\\agent\\mcp.json'")).toBe(
      "parent-directory traversal",
    );
  });

  it("blocks absolute drive paths, not URL schemes", () => {
    expect(looksLikeShellEscape("type C:\\Windows\\win.ini")).toBe("absolute drive path");
    expect(looksLikeShellEscape("dir D:/data")).toBe("absolute drive path");
    expect(looksLikeShellEscape("--path=C:\\secret")).toBe("absolute drive path");
  });
});

type Step = { title: string; status: string };
type ToolResultContent = Array<{ type: string; text?: string }>;

/** The subset of `pi` this extension uses, with every handler reachable. */
function fakePi() {
  const handlers = new Map<string, Array<(event: never) => unknown>>();
  const tools: Array<{
    name: string;
    promptGuidelines?: string[];
    execute: (id: string, params: { steps: Step[] }) => Promise<unknown>;
  }> = [];
  const api = {
    on(name: string, handler: (event: never) => unknown) {
      handlers.set(name, [...(handlers.get(name) ?? []), handler]);
    },
    registerTool(tool: (typeof tools)[number]) {
      tools.push(tool);
    },
  };
  return {
    api: api as unknown as ExtensionAPI,
    tools,
    /** Runs every handler of one lifecycle event; returns what they returned. */
    emit(event: string, payload: unknown): unknown[] {
      return (handlers.get(event) ?? []).map((handler) => handler(payload as never));
    },
  };
}

function toolResult(toolName: string, content: string, input: unknown = {}) {
  return {
    type: "tool_result",
    toolName,
    toolCallId: `call_${toolName}`,
    input,
    content: [{ type: "text", text: content }],
    isError: false,
  };
}

const steps = (...statuses: string[]): Step[] =>
  statuses.map((status, index) => ({ title: `step ${index + 1}`, status }));

/** Drives `count` ordinary tool results; returns the reminder of each call. */
function runCalls(env: ReturnType<typeof fakePi>, count: number): Array<string | null> {
  return Array.from({ length: count }, (_, index) => {
    const results = env.emit("tool_result", toolResult("read", `result ${index + 1}`));
    const patch = results.at(-1) as { content?: ToolResultContent } | undefined;
    const text = patch?.content?.at(-1)?.text ?? null;
    return text === CHECKLIST_REMINDER ? CHECKLIST_REMINDER : null;
  });
}

function harness() {
  const env = fakePi();
  extension(env.api);
  return env;
}

describe("the checklist freshness reminder", () => {
  it("keeps a live checklist through explicit guidelines", () => {
    const env = harness();
    const tool = env.tools.find((item) => item.name === "update_steps");
    expect(tool).toBeDefined();
    const guidelines = (tool?.promptGuidelines ?? []).join("\n");
    expect(guidelines).toContain("update_steps");
    expect(guidelines).toMatch(/every transition to the next step/i);
    expect(guidelines).toMatch(/every step closed/i);
  });

  it("fires on the tenth other tool call, not the ninth", () => {
    const env = harness();
    env.emit("tool_result", toolResult("update_steps", "Checklist updated", { steps: steps("done", "in_progress") }));

    const reminders = runCalls(env, CHECKLIST_REMINDER_AFTER_CALLS);
    expect(reminders.slice(0, -1).every((value) => value === null)).toBe(true);
    expect(reminders.at(-1)).toBe(CHECKLIST_REMINDER);
    expect(CHECKLIST_REMINDER).toBe(
      "[Checklist reminder: 10 tool calls since last update_steps — update completed step statuses before continuing.]",
    );
  });

  it("appends the reminder after the tool's own text instead of replacing it", () => {
    const env = harness();
    env.emit("tool_result", toolResult("update_steps", "Checklist updated", { steps: steps("pending") }));
    for (let index = 1; index < CHECKLIST_REMINDER_AFTER_CALLS; index += 1) {
      env.emit("tool_result", toolResult("read", `result ${index}`));
    }

    const [patch] = env.emit("tool_result", toolResult("bash", "line one")) as Array<{
      content: ToolResultContent;
    }>;
    expect(patch.content).toEqual([
      { type: "text", text: "line one" },
      { type: "text", text: CHECKLIST_REMINDER },
    ]);
  });

  it("does not spam the eleventh call", () => {
    const env = harness();
    env.emit("tool_result", toolResult("update_steps", "Checklist updated", { steps: steps("in_progress") }));
    runCalls(env, CHECKLIST_REMINDER_AFTER_CALLS);

    expect(runCalls(env, 1)[0]).toBeNull();
    // The silent call above already consumed one slot of the next window, so a
    // full window from there is nine more calls, not ten.
    const again = runCalls(env, CHECKLIST_REMINDER_AFTER_CALLS - 1);
    expect(again.slice(0, -1).every((value) => value === null)).toBe(true);
    expect(again.at(-1)).toBe(CHECKLIST_REMINDER);
  });

  it("stays silent without a checklist", () => {
    const env = harness();
    expect(runCalls(env, CHECKLIST_REMINDER_AFTER_CALLS * 2).every((value) => value === null)).toBe(
      true,
    );
  });

  it("stays silent when every step is already closed", () => {
    const env = harness();
    env.emit(
      "tool_result",
      toolResult("update_steps", "Checklist updated", {
        steps: steps("done", "failed", "skipped"),
      }),
    );

    expect(runCalls(env, CHECKLIST_REMINDER_AFTER_CALLS * 2).every((value) => value === null)).toBe(
      true,
    );
  });

  it("restarts the count after another update_steps", () => {
    const env = harness();
    env.emit("tool_result", toolResult("update_steps", "Checklist updated", { steps: steps("in_progress") }));
    runCalls(env, CHECKLIST_REMINDER_AFTER_CALLS - 1);

    env.emit("tool_result", toolResult("update_steps", "Checklist updated", { steps: steps("in_progress") }));
    expect(runCalls(env, CHECKLIST_REMINDER_AFTER_CALLS - 1).every((value) => value === null)).toBe(
      true,
    );
    expect(runCalls(env, 1)[0]).toBe(CHECKLIST_REMINDER);
  });

  it("forgets the previous run on agent_start", () => {
    const env = harness();
    env.emit("tool_result", toolResult("update_steps", "Checklist updated", { steps: steps("pending") }));
    runCalls(env, CHECKLIST_REMINDER_AFTER_CALLS - 1);

    env.emit("agent_start", { type: "agent_start" });
    expect(runCalls(env, CHECKLIST_REMINDER_AFTER_CALLS - 1).every((value) => value === null)).toBe(
      true,
    );

    // The next run's checklist restarts from the model's own report.
    env.emit("tool_result", toolResult("update_steps", "Checklist updated", { steps: steps("in_progress") }));
    expect(runCalls(env, CHECKLIST_REMINDER_AFTER_CALLS - 1).every((value) => value === null)).toBe(
      true,
    );
    expect(runCalls(env, 1)[0]).toBe(CHECKLIST_REMINDER);
  });

  it("ignores a malformed checklist instead of crashing the run", () => {
    const env = harness();
    env.emit("tool_result", toolResult("update_steps", "Checklist updated", { steps: "nope" }));
    env.emit("tool_result", toolResult("update_steps", "Checklist updated", { steps: steps("done") }));

    expect(runCalls(env, CHECKLIST_REMINDER_AFTER_CALLS).every((value) => value === null)).toBe(true);
  });
});

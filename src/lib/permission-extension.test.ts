import path from "node:path";
import { describe, expect, it, vi } from "vitest";
import type { BashToolOptions, ExtensionAPI } from "@earendil-works/pi-coding-agent";

const createBashToolDefinitionMock = vi.hoisted(() =>
  vi.fn((cwd: string, options?: BashToolOptions) => ({
    name: "bash",
    label: "bash",
    description: "mock bash",
    parameters: {},
    cwd,
    options,
    execute: async () => ({ content: [], details: {} }),
  })),
);

vi.mock("@earendil-works/pi-coding-agent", () => ({
  createBashToolDefinition: createBashToolDefinitionMock,
}));

import extension, {
  CHECKLIST_REMINDER,
  CHECKLIST_REMINDER_AFTER_CALLS,
  LOOP_CONSECUTIVE_ERROR_THRESHOLD,
  LOOP_DETECTOR_NUDGE,
  LOOP_EDIT_THRASH_THRESHOLD,
  LOOP_ERROR_THRESHOLD,
  OBSERVATION_HEAD_LINES,
  OBSERVATION_KEEP_RECENT,
  OBSERVATION_MIN_CHARS,
  OBSERVATION_TAIL_LINES,
  OBSERVATION_TOTAL_BUDGET_CHARS,
  PRE_COMPLETION_VERIFICATION_NUDGE,
  SHOW_PREVIEW_TOOL,
  applyHashlineEdits,
  approvalScopeFor,
  checkEnvelopeToolGate,
  formatHashlines,
  isSafeReadOnlyBash,
  lineHash,
  looksLikeShellEscape,
  maskOldObservations,
  parseAnchor,
  preview,
  sanitizeBashSpawnContext,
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

  it("allows sandboxed absolute paths while blocking outside and deny roots", () => {
    const deniedRoot = path.join(process.cwd(), ".git");
    const sandbox = {
      executionMode: "smart" as const,
      readRoots: [process.cwd()],
      writeRoots: [process.cwd()],
      denyRoots: [deniedRoot],
      allowedFiles: [],
      approvedScopes: [],
    };
    const safeFile = path.join(process.cwd(), "package.json");
    const deniedFile = path.join(deniedRoot, "HEAD");
    expect(looksLikeShellEscape(`type ${safeFile}`, sandbox)).toBeNull();
    expect(looksLikeShellEscape(`type ${deniedFile}`, sandbox)).toBe("runtime path");
    expect(looksLikeShellEscape("type C:\\Windows\\win.ini", sandbox)).toBe("absolute drive path");
    expect(looksLikeShellEscape("cat ../secret", sandbox)).toBe("parent-directory traversal");
  });
});

describe("smart mode read-only bash allowlist and approval scopes", () => {
  it("allows safe read-only inspection commands and safe pipes", () => {
    expect(isSafeReadOnlyBash("git status")).toBe(true);
    expect(isSafeReadOnlyBash("git diff --stat")).toBe(true);
    expect(isSafeReadOnlyBash("git log -n 10 --oneline")).toBe(true);
    expect(isSafeReadOnlyBash("ls -la | head -n 20")).toBe(true);
    expect(isSafeReadOnlyBash("rg TODO src | wc -l")).toBe(true);
    expect(isSafeReadOnlyBash("node --version")).toBe(true);
    expect(isSafeReadOnlyBash("python3 --version")).toBe(true);
  });

  it("rejects redirects, chaining, subshells, and mutating commands", () => {
    expect(isSafeReadOnlyBash("echo hi > out.txt")).toBe(false);
    expect(isSafeReadOnlyBash("git status && rm -rf .")).toBe(false);
    expect(isSafeReadOnlyBash("git status; whoami")).toBe(false);
    expect(isSafeReadOnlyBash("cat $(whoami)")).toBe(false);
    expect(isSafeReadOnlyBash("git branch -D feature")).toBe(false);
    expect(isSafeReadOnlyBash("git tag -d v1")).toBe(false);
    expect(isSafeReadOnlyBash("find . -delete")).toBe(false);
    expect(isSafeReadOnlyBash("find . -exec rm {} +")).toBe(false);
    expect(isSafeReadOnlyBash("npm test")).toBe(false);
    expect(isSafeReadOnlyBash("rm -rf dist")).toBe(false);
  });

  it("derives stable session approval scopes", () => {
    expect(approvalScopeFor("edit")).toBe("writes");
    expect(approvalScopeFor("write")).toBe("writes");
    expect(approvalScopeFor("bash")).toBe("bash");
    expect(approvalScopeFor("mcp__jira__create_issue")).toBe("mcp:jira");
    expect(approvalScopeFor("custom_tool")).toBe("tool:custom_tool");
  });

  it("formats write and edit approval previews as readable multiline text instead of escaped JSON", () => {
    const writeText = preview("write", {
      path: "game.html",
      content: "<!doctype html>\n<style>\n  .hud { gap: 12px; }\n</style>",
    });
    expect(writeText).toContain("Path: game.html (4 lines)");
    expect(writeText).toContain(".hud { gap: 12px; }");
    expect(writeText).not.toContain("\\n");

    const editText = preview("edit", {
      path: "src/app.ts",
      edits: [{ op: "replace", start: "10:ab", content: "const x = 1;\nconst y = 2;" }],
    });
    expect(editText).toContain("Path: src/app.ts");
    expect(editText).toContain("replace 10:ab");
    expect(editText).toContain("const y = 2;");
    expect(editText).not.toContain("\\n");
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

function toolResult(toolName: string, content: string, input: unknown = {}, isError = false) {
  return {
    type: "tool_result",
    toolName,
    toolCallId: `call_${toolName}`,
    input,
    content: [{ type: "text", text: content }],
    isError,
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

describe("hashline engine", () => {
  it("computes stable 2-hex hashes ignoring trailing CR and parses anchors strictly", () => {
    expect(lineHash("const x = 1;")).toBe(lineHash("const x = 1;\r"));
    expect(lineHash("const x = 1;")).toMatch(/^[0-9a-f]{2}$/);
    expect(parseAnchor(`12:${lineHash("abc")}`)).toEqual({ line: 12, hash: lineHash("abc") });
    expect(parseAnchor("0:ab")).toBeNull();
    expect(parseAnchor("1:xyz")).toBeNull();
    expect(formatHashlines(["a", "b"], 5)).toBe(
      `5:${lineHash("a")}|a\n6:${lineHash("b")}|b`,
    );
  });

  it("applies atomic batch edits bottom-up preserving CRLF and trailing newline", () => {
    const src = "one\r\ntwo\r\nthree\r\n";
    const h1 = `1:${lineHash("one")}`;
    const h2 = `2:${lineHash("two")}`;
    const h3 = `3:${lineHash("three")}`;
    const res = applyHashlineEdits(src, [
      { op: "replace", start: h1, content: "ONE" },
      { op: "insert_after", start: h2, content: "two-point-five" },
      { op: "delete", start: h3 },
    ]);
    expect(res.ok).toBe(true);
    if (!res.ok) return;
    expect(res.content).toBe("ONE\r\ntwo\r\ntwo-point-five\r\n");
    expect(res.preview).toContain(`1:${lineHash("ONE")}|ONE`);
  });

  it("rejects stale anchors with live ±5 line diagnostic snippet and leaves source untouched", () => {
    const src = "alpha\nbeta\ngamma\n";
    const badHash = lineHash("alpha") === "ff" ? "00" : "ff";
    const res = applyHashlineEdits(src, [
      { op: "replace", start: `1:${badHash}`, content: "ALPHA" },
    ]);
    expect(res.ok).toBe(false);
    if (res.ok) return;
    expect(res.error).toContain("Anchor mismatch");
    expect(res.error).toContain(`1:${lineHash("alpha")}|alpha`);
  });

  it("rejects overlapping edits", () => {
    const src = "a\nb\nc\n";
    const h1 = `1:${lineHash("a")}`;
    const h2 = `2:${lineHash("b")}`;
    const res = applyHashlineEdits(src, [
      { op: "replace", start: h1, end: h2, content: "ab" },
      { op: "insert_after", start: h1, content: "x" },
    ]);
    expect(res.ok).toBe(false);
    if (res.ok) return;
    expect(res.error).toContain("Overlapping");
  });
});

describe("loop detector and pre-completion verification gate", () => {
  function lastNudge(results: unknown[]): string | null {
    const patch = results.at(-1) as { content?: ToolResultContent } | undefined;
    return patch?.content?.at(-1)?.text ?? null;
  }

  it("fires loop detector after LOOP_ERROR_THRESHOLD identical failing calls and resets", () => {
    const env = harness();
    for (let i = 1; i < LOOP_ERROR_THRESHOLD; i += 1) {
      const res = env.emit("tool_result", toolResult("edit", "Anchor mismatch", { path: "a.ts" }, true));
      expect(lastNudge(res)).toBeNull();
    }
    const trigger = env.emit("tool_result", toolResult("edit", "Anchor mismatch", { path: "a.ts" }, true));
    expect(lastNudge(trigger)).toBe(LOOP_DETECTOR_NUDGE);

    // Counter resets after firing
    const next = env.emit("tool_result", toolResult("edit", "Anchor mismatch", { path: "a.ts" }, true));
    expect(lastNudge(next)).toBeNull();
  });

  it("fires loop detector after LOOP_CONSECUTIVE_ERROR_THRESHOLD mixed failing calls", () => {
    const env = harness();
    for (let i = 1; i < LOOP_CONSECUTIVE_ERROR_THRESHOLD; i += 1) {
      const res = env.emit("tool_result", toolResult("bash", "fail", { command: `cmd-${i}` }, true));
      expect(lastNudge(res)).toBeNull();
    }
    const trigger = env.emit(
      "tool_result",
      toolResult("bash", "fail", { command: `cmd-${LOOP_CONSECUTIVE_ERROR_THRESHOLD}` }, true),
    );
    expect(lastNudge(trigger)).toBe(LOOP_DETECTOR_NUDGE);
  });

  it("fires loop detector after LOOP_EDIT_THRASH_THRESHOLD consecutive edits on same file", () => {
    const env = harness();
    for (let i = 1; i < LOOP_EDIT_THRASH_THRESHOLD; i += 1) {
      const res = env.emit("tool_result", toolResult("edit", "ok", { path: "src/app.ts" }, false));
      expect(lastNudge(res)).toBeNull();
    }
    const trigger = env.emit("tool_result", toolResult("edit", "ok", { path: "src/app.ts" }, false));
    expect(lastNudge(trigger)).toBe(LOOP_DETECTOR_NUDGE);
  });

  it("triggers pre-completion verification nudge when closing steps after file edits without bash", () => {
    const env = harness();
    env.emit("tool_result", toolResult("edit", "ok", { path: "src/app.ts" }, false));
    const closed = env.emit(
      "tool_result",
      toolResult("update_steps", "Checklist updated", { steps: steps("done") }),
    );
    expect(lastNudge(closed)).toBe(PRE_COMPLETION_VERIFICATION_NUDGE);

    // Only fires once per unverified mutation batch; stays silent after bash verification
    env.emit("tool_result", toolResult("bash", "tests passed", { command: "npm test" }, false));
    const closedAfterVerify = env.emit(
      "tool_result",
      toolResult("update_steps", "Checklist updated", { steps: steps("done") }),
    );
    expect(lastNudge(closedAfterVerify)).toBeNull();
  });

  it("stays silent on pre-completion gate when no files were mutated", () => {
    const env = harness();
    env.emit("tool_result", toolResult("read", "1:aa|hi", { path: "README.md" }, false));
    const closed = env.emit(
      "tool_result",
      toolResult("update_steps", "Checklist updated", { steps: steps("done") }),
    );
    expect(lastNudge(closed)).toBeNull();
  });
});

describe("observation masking and subagent registration", () => {
  function bigOutput(lines = 45): string {
    return Array.from({ length: lines }, (_, i) => `line-${i + 1}: ${"x".repeat(70)}`).join("\n");
  }

  it("preserves all tool outputs while total chars stay within OBSERVATION_TOTAL_BUDGET_CHARS", () => {
    const messages = Array.from({ length: OBSERVATION_KEEP_RECENT + 3 }, (_, i) => ({
      role: "toolResult",
      toolName: "read",
      content: [{ type: "text", text: `line-1: small output ${i}` }],
    }));

    const { messages: kept, maskedCount } = maskOldObservations(messages);
    expect(maskedCount).toBe(0);
    expect(kept).toBe(messages);
  });

  it("masks oldest bulky toolResult entries when over budget and keeps recent verbatim", () => {
    const total = OBSERVATION_KEEP_RECENT + 2;
    const messages = Array.from({ length: total }, (_, i) => ({
      role: "toolResult",
      toolName: "read",
      content: [{ type: "text", text: bigOutput(45) + `\nmarker-${i}` }],
    }));
    // Sanity check that fixture actually exceeds budget
    const totalChars = messages.reduce((sum, m) => sum + m.content[0].text.length, 0);
    expect(totalChars).toBeGreaterThan(OBSERVATION_TOTAL_BUDGET_CHARS);

    const { messages: masked, maskedCount } = maskOldObservations(messages);
    expect(maskedCount).toBe(2);
    const firstText = (masked[0].content as Array<{ type: string; text?: string }>)[0]?.text ?? "";
    expect(firstText).toContain("[Observation masked: read output");
    expect(firstText.split("\n").length).toBeLessThanOrEqual(
      OBSERVATION_HEAD_LINES + OBSERVATION_TAIL_LINES + 2,
    );
    expect(firstText).toContain("marker-0");

    // Recent ones remain untouched
    const recentIdx = OBSERVATION_KEEP_RECENT + 1;
    const recentText = (masked[recentIdx].content as Array<{ type: string; text?: string }>)[0]?.text ?? "";
    expect(recentText).not.toContain("[Observation masked:");
    expect(recentText).toContain("line-10:");
  });

  it("skips exempt tools, small outputs, already-masked outputs, and preserves non-text blocks", () => {
    const small = "x".repeat(OBSERVATION_MIN_CHARS - 10);
    const messages = [
      {
        role: "toolResult",
        toolName: "update_steps",
        content: [{ type: "text", text: bigOutput(45) }],
      },
      {
        role: "toolResult",
        toolName: "explore",
        content: [{ type: "text", text: bigOutput(45) }],
      },
      {
        role: "toolResult",
        toolName: "read",
        content: [{ type: "text", text: small }],
      },
      {
        role: "toolResult",
        toolName: "read",
        content: [
          { type: "text", text: bigOutput(45) },
          { type: "image", data: "abc", mimeType: "image/png" },
        ],
      },
      ...Array.from({ length: OBSERVATION_KEEP_RECENT }, () => ({
        role: "toolResult",
        toolName: "read",
        content: [{ type: "text", text: bigOutput(40) }],
      })),
    ];

    const firstPass = maskOldObservations(messages);
    expect(firstPass.maskedCount).toBe(1);
    const mixedContent = firstPass.messages[3].content as Array<{ type: string; text?: string }>;
    expect(mixedContent[0]?.text).toContain("[Observation masked:");
    expect(mixedContent[1]).toEqual({ type: "image", data: "abc", mimeType: "image/png" });

    // Second pass is idempotent
    const secondPass = maskOldObservations(firstPass.messages);
    expect(secondPass.maskedCount).toBe(0);
  });

  it("registers show_preview unconditionally and explore/ask_oracle only at top depth", () => {
    const prev = process.env.G_HARNESS_SUBAGENT_DEPTH;
    try {
      delete process.env.G_HARNESS_SUBAGENT_DEPTH;
      const top = harness();
      expect(top.tools.some((t) => t.name === SHOW_PREVIEW_TOOL)).toBe(true);
      expect(top.tools.some((t) => t.name === "explore")).toBe(true);
      expect(top.tools.some((t) => t.name === "ask_oracle")).toBe(true);

      process.env.G_HARNESS_SUBAGENT_DEPTH = "1";
      const nested = harness();
      expect(nested.tools.some((t) => t.name === SHOW_PREVIEW_TOOL)).toBe(true);
      expect(nested.tools.some((t) => t.name === "explore")).toBe(false);
      expect(nested.tools.some((t) => t.name === "ask_oracle")).toBe(false);
    } finally {
      if (prev === undefined) delete process.env.G_HARNESS_SUBAGENT_DEPTH;
      else process.env.G_HARNESS_SUBAGENT_DEPTH = prev;
    }
  });

  it("overrides bash with exposeSessionEnvironment=false and sanitizes PI/harness/secret env and agent PATH", () => {
    createBashToolDefinitionMock.mockClear();
    const env = harness();
    expect(env.tools.some((t) => t.name === "bash")).toBe(true);
    expect(createBashToolDefinitionMock).toHaveBeenCalledTimes(1);
    const [, options] = createBashToolDefinitionMock.mock.calls[0] ?? [];
    expect(options?.exposeSessionEnvironment).toBe(false);
    expect(typeof options?.spawnHook).toBe("function");

    const sep = process.platform === "win32" ? ";" : ":";
    const agentDir =
      process.platform === "win32"
        ? "C:\\runtime\\chats\\s1\\agent"
        : "/tmp/runtime/chats/s1/agent";
    const agentBin = path.join(agentDir, "bin");
    const hostPiBin =
      process.platform === "win32"
        ? path.win32.join("C:\\Users\\demo", ".pi", "agent", "bin")
        : path.posix.join("/home/user", ".pi", "agent", "bin");
    const safeBin = process.platform === "win32" ? "C:\\Windows\\System32" : "/usr/bin";

    const sanitized = sanitizeBashSpawnContext(
      {
        command: "env",
        cwd: process.cwd(),
        env: {
          PATH: `${agentBin}${sep}${hostPiBin}${sep}${safeBin}`,
          HOME: "/home/user",
          LANG: "en_US.UTF-8",
          PI_CODING_AGENT: "true",
          PI_CODING_AGENT_DIR: agentDir,
          PI_SESSION_ID: "ses-1",
          PI_SESSION_FILE: "/tmp/ses.jsonl",
          PI_PROVIDER: "openai",
          PI_MODEL: "gpt-5",
          PI_LLM_API_KEY: "sk-secret",
          PI_HARNESS_SANDBOX_FILE: "/tmp/sandbox.json",
          G_HARNESS_BG_PORT: "12345",
          G_HARNESS_BG_TOKEN: "tok-secret",
          G_HARNESS_SUBAGENT_DEPTH: "1",
          OPENAI_API_KEY: "sk-openai",
          anthropic_api_key: "sk-ant",
        },
      },
      [agentDir],
    );

    expect(sanitized.env).toEqual({
      PATH: safeBin,
      HOME: "/home/user",
      LANG: "en_US.UTF-8",
    });
  });

  it("enforces sandbox v2 TTL, bash kill-switch, and per-tool allowlist even in auto mode", () => {
    const baseSandbox = {
      executionMode: "auto",
      writeRoots: [process.cwd()],
      readRoots: [process.cwd()],
      allowedFiles: [],
      denyRoots: [],
      sessionId: "ses-v2",
      approvedScopes: ["bash", "writes"],
    };

    expect(checkEnvelopeToolGate("bash", baseSandbox)).toBeNull();

    // Hard bash kill-switch overrides auto mode and approvedScopes.
    const noBash = { ...baseSandbox, allowBash: false };
    expect(checkEnvelopeToolGate("bash", noBash)).toEqual({
      block: true,
      reason: "Sandbox capability envelope forbids bash execution",
    });
    expect(checkEnvelopeToolGate("read", noBash)).toBeNull();

    // Per-tool & wildcard MCP allowlist.
    const scoped = {
      ...baseSandbox,
      toolAllowlist: ["read", "mcp__harness_office__*"],
    };
    expect(checkEnvelopeToolGate("read", scoped)).toBeNull();
    expect(checkEnvelopeToolGate("mcp__harness_office__inspect_document", scoped)).toBeNull();
    expect(checkEnvelopeToolGate("write", scoped)?.block).toBe(true);
    expect(checkEnvelopeToolGate("mcp__external__drop_table", scoped)?.block).toBe(true);

    // Expired or malformed TTL fails closed.
    const now = Date.parse("2026-12-25T00:00:00Z");
    expect(
      checkEnvelopeToolGate("read", { ...baseSandbox, expiresAt: "2026-12-25T01:00:00Z" }, now),
    ).toBeNull();
    expect(
      checkEnvelopeToolGate("read", { ...baseSandbox, expiresAt: "2026-12-24T23:59:59Z" }, now)
        ?.reason,
    ).toContain("expired");
    expect(
      checkEnvelopeToolGate("read", { ...baseSandbox, expiresAt: "invalid-date" }, now)?.reason,
    ).toContain("malformed expiresAt");
  });
});

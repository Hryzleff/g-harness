import { describe, expect, it } from "vitest";
import { cleanCommand, commandOf, firstLine, toolSummary } from "./tool-summary";
import type { ToolCall } from "./types";

function call(toolName: string, args: Record<string, unknown>, serverId = "pi"): ToolCall {
  return {
    id: `call-${toolName}`,
    serverId,
    serverName: "pi · built-in tool",
    toolName,
    args,
    status: "success",
    durationMs: 12,
    createdAt: "2026-02-14T10:00:00.000Z",
  };
}

describe("cleanCommand", () => {
  it("drops the cd wrapper so the command itself is visible", () => {
    expect(cleanCommand('cd "C:/work/project" && cargo test --lib')).toBe(
      "cargo test --lib",
    );
    expect(cleanCommand("cd $(pwd) && npm run build")).toBe("npm run build");
    expect(cleanCommand("cd /c/project && cd sub && npm test")).toBe("npm test");
    expect(cleanCommand("cd /c/project; npm run check")).toBe("npm run check");
  });

  it("keeps a bare cd: it is the whole command", () => {
    expect(cleanCommand("cd /c/project")).toBe("cd /c/project");
    expect(cleanCommand('cd "C:/a b" && ')).toBe('cd "C:/a b" &&');
  });

  it("leaves a command without a wrapper untouched", () => {
    expect(cleanCommand("cargo fmt --check")).toBe("cargo fmt --check");
    expect(cleanCommand("  npm.cmd test  ")).toBe("npm.cmd test");
  });
});

describe("firstLine", () => {
  it("takes the first non-empty line and truncates it", () => {
    expect(firstLine("\n\n  const a = 1;\nconst b = 2;")).toBe("const a = 1;");
    expect(firstLine("x".repeat(120)).length).toBe(97);
  });
});

describe("toolSummary", () => {
  it("shows the cleaned shell command for bash", () => {
    const summary = toolSummary(
      call("bash", { command: 'cd "C:/p" && cargo clippy --all-targets -- -D warnings' }),
    );
    expect(summary).toBe("cargo clippy --all-targets -- -D warnings");
  });

  it("shows the first line of a codemode script", () => {
    const summary = toolSummary(call("codemode", { code: "const files = tools.ls();\nreturn files;" }));
    expect(summary).toBe("const files = tools.ls();");
  });

  it("shows the target of a file tool and the arguments of an MCP call", () => {
    expect(toolSummary(call("read", { path: "src/lib/store.ts" }))).toBe("src/lib/store.ts");
    expect(toolSummary(call("grep", { pattern: "update_steps", path: "src" }))).toBe(
      "update_steps · src",
    );
    expect(toolSummary(call("query", { sql: "select 1" }, "db"))).toBe("sql");
  });

  it("has no payload for a tool without a command", () => {
    expect(commandOf(call("read", { path: "a.ts" }))).toBeNull();
  });
});

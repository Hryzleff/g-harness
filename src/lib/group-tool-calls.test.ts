import { describe, expect, it } from "vitest";
import { groupToolCalls, type ToolItem } from "./group-tool-calls";
import type { ToolCall } from "./types";

let seq = 0;

function item(toolName: string, extra: Partial<ToolCall> = {}): ToolItem {
  seq += 1;
  const toolCall: ToolCall = {
    id: `call-${seq}`,
    serverId: "local",
    serverName: "local",
    toolName,
    args: {},
    status: "success",
    createdAt: "2026-12-07T00:00:00Z",
    ...extra,
  };
  return {
    toolCall,
    result: toolCall.result ?? undefined,
    status: toolCall.status,
    durationMs: toolCall.durationMs ?? undefined,
  };
}

describe("groupToolCalls", () => {
  it("collapses a consecutive read-only run and keeps tables separate", () => {
    const groups = groupToolCalls([
      item("read"),
      item("grep"),
      item("sql-result"),
      item("ls"),
      item("read"),
    ]);
    expect(groups.map((g) => g.kind)).toEqual(["read-group", "single", "read-group"]);
    expect(groups[0].kind === "read-group" && groups[0].items).toHaveLength(2);
  });

  it("keeps a lone read-only call as a group of one", () => {
    const groups = groupToolCalls([item("find")]);
    expect(groups).toHaveLength(1);
    expect(groups[0].kind).toBe("read-group");
    expect(groups[0].kind === "read-group" && groups[0].items).toHaveLength(1);
  });

  it("does not collapse a read through a table result", () => {
    const groups = groupToolCalls([
      item("read"),
      item("read", {
        result: { kind: "table", columns: ["a"], rows: [[1]], rowCount: 1 },
      }),
      item("grep"),
    ]);
    expect(groups.map((g) => g.kind)).toEqual(["read-group", "single", "read-group"]);
    expect(groups[1].kind === "single" && groups[1].item.toolCall.toolName).toBe("read");
  });

  it("keeps mcp and sql calls out of the run", () => {
    const groups = groupToolCalls([item("sql-result"), item("grep"), item("mcp__db__query")]);
    expect(groups.map((g) => g.kind)).toEqual(["single", "read-group", "single"]);
  });

  it("returns nothing for an empty message", () => {
    expect(groupToolCalls([])).toEqual([]);
  });
});

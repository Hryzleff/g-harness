import { describe, expect, it } from "vitest";
import { summarizeToolFooter } from "./tool-footer";

describe("summarizeToolFooter", () => {
  it("returns null when no tools ran", () => {
    expect(summarizeToolFooter([])).toBeNull();
  });

  it("does not claim MCP verification for built-in pi tools", () => {
    const summary = summarizeToolFooter([{ serverId: "pi" }, { serverId: "pi" }]);
    expect(summary).toEqual({
      label: "Использованы инструменты",
      countText: "2 вызова",
      hasMcp: false,
    });
  });

  it("reports MCP verification and counts only MCP calls when external tools ran", () => {
    const summary = summarizeToolFooter([
      { serverId: "pi" },
      { serverId: "mcp-postgres" },
      { serverId: "harness-memory" },
    ]);
    expect(summary).toEqual({
      label: "Ответ проверен по MCP-источникам",
      countText: "2 вызова MCP",
      hasMcp: true,
    });
  });
});

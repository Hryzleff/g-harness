import type { ToolCall } from "./types";
import { plural } from "./utils";

export type ToolFooterSummary = {
  label: string;
  countText: string;
  hasMcp: boolean;
};

/**
 * Summarizes the tools executed during one assistant message without claiming
 * MCP verification when only built-in `pi` tools ran.
 */
export function summarizeToolFooter(toolCalls: Pick<ToolCall, "serverId">[]): ToolFooterSummary | null {
  const total = toolCalls.length;
  if (total === 0) return null;
  const mcpCount = toolCalls.filter((call) => call.serverId !== "pi").length;
  if (mcpCount > 0) {
    return {
      label: "Ответ проверен по MCP-источникам",
      countText: `${mcpCount} ${plural(mcpCount, ["вызов", "вызова", "вызовов"])} MCP`,
      hasMcp: true,
    };
  }
  return {
    label: "Использованы инструменты",
    countText: `${total} ${plural(total, ["вызов", "вызова", "вызовов"])}`,
    hasMcp: false,
  };
}

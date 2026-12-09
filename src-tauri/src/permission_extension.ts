import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

// Read-only built-ins and the native session-memory tool run without a dialog
// in Smart mode. Every external MCP tool and every mutation asks first.
const READ_ONLY_TOOLS = new Set(["read", "grep", "find", "ls"]);
const MEMORY_TOOLS = new Set([
  "search_sessions",
  "mcp__harness_memory__search_sessions",
]);
const WRITE_TOOLS = new Set(["edit", "write", "bash"]);

function blocked(reason: string) {
  return { block: true, reason };
}

function preview(toolName: string, input: Record<string, unknown>): string {
  if (toolName === "bash") return `Command:\n${String(input.command ?? "")}`;
  const payload = JSON.stringify(input ?? {});
  return payload.length > 1200 ? `${payload.slice(0, 1200)}...` : payload;
}

export default function (pi: ExtensionAPI) {
  const mode = process.env.PI_HARNESS_EXECUTION_MODE ?? "smart";

  pi.on("tool_call", async (event, ctx) => {
    const toolName = event.toolName;
    const input = (event.input ?? {}) as Record<string, unknown>;
    const memory = MEMORY_TOOLS.has(toolName);
    const readOnly = READ_ONLY_TOOLS.has(toolName);

    if (mode === "readonly" && WRITE_TOOLS.has(toolName)) {
      return blocked(`Readonly mode blocks ${toolName}`);
    }

    if (mode === "auto") return undefined;
    if (mode === "smart" && (readOnly || memory)) return undefined;
    if (mode === "readonly" && (readOnly || memory)) return undefined;

    const confirmed = await ctx.ui.confirm(
      `Allow tool: ${toolName} (${mode})`,
      preview(toolName, input),
    );
    if (!confirmed) {
      return blocked(`User rejected ${toolName}`);
    }
    return undefined;
  });
}

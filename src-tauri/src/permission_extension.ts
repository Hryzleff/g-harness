import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

// Read-only built-ins are the only tools Smart mode may run without asking.
const READ_ONLY_TOOLS = new Set(["read", "grep", "find", "ls"]);

export default function (pi: ExtensionAPI) {
  const mode = process.env.PI_HARNESS_EXECUTION_MODE ?? "smart";
  if (mode === "auto") return;

  pi.on("tool_call", async (event, ctx) => {
    if (mode === "smart" && READ_ONLY_TOOLS.has(event.toolName)) return undefined;

    const raw = JSON.stringify(event.input ?? {});
    const message = raw.length > 1200 ? `${raw.slice(0, 1200)}...` : raw;
    const confirmed = await ctx.ui.confirm(`Allow tool: ${event.toolName}`, message);
    if (!confirmed) {
      return { block: true, reason: `User rejected ${event.toolName}` };
    }
    return undefined;
  });
}

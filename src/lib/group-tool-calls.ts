import type { ToolCall, ToolResult } from "./types";

/** pi's built-in read-only tools — the only ones a `ReadGroupCard` may collapse. */
export const READ_ONLY_TOOLS = ["read", "grep", "find", "ls"] as const;

/**
 * Server id `pi_bridge::tool_call_from_execution` stamps on every built-in tool
 * call (name `pi`, label `pi · built-in tool`). MCP calls keep their own server
 * id and only their *name* arrives with the `mcp__server__` prefix stripped, so a
 * name-only test would fold an MCP server's own `read`/`grep`/`ls` into the
 * built-in group and its card would disappear.
 */
export const BUILTIN_TOOL_SERVER_ID = "pi";

export type ToolItem = {
  toolCall: ToolCall;
  result?: ToolResult;
  status: string;
  durationMs?: number;
};

export type ToolGroup =
  | { kind: "read-group"; items: ToolItem[] }
  | { kind: "single"; item: ToolItem };

/** A transcript `ToolCall` already carries the result and timing; keep them on the item. */
export function toToolItem(call: ToolCall): ToolItem {
  return {
    toolCall: call,
    result: call.result ?? undefined,
    status: call.status,
    durationMs: call.durationMs ?? undefined,
  };
}

/**
 * Table results are rendered by `DataGrid`, so such a call must break the run even
 * when its name is read-only (review focus: a read must not be collapsed through a
 * `tool_call_result` of another kind).
 */
function isReadOnly(item: ToolItem): boolean {
  // A built-in call is identified by its server id, not by its name alone: an
  // MCP tool is already stripped of its `mcp__server__` prefix by the time it
  // reaches the transcript.
  if (item.toolCall.serverId !== BUILTIN_TOOL_SERVER_ID) return false;
  const name = item.toolCall.toolName.trim().toLowerCase();
  if (!(READ_ONLY_TOOLS as readonly string[]).includes(name)) return false;
  return item.result?.kind !== "table";
}

/**
 * Collapses consecutive `read/grep/find/ls` calls into one `read-group`. Any other
 * tool breaks the run and stays a `single`. A lone read-only call is a group of one —
 * `ReadGroupCard` decides how compact it renders.
 */
export function groupToolCalls(items: ToolItem[]): ToolGroup[] {
  const groups: ToolGroup[] = [];
  let run: ToolItem[] = [];

  const flush = () => {
    if (run.length === 0) return;
    groups.push({ kind: "read-group", items: run });
    run = [];
  };

  for (const item of items) {
    if (isReadOnly(item)) {
      run.push(item);
      continue;
    }
    flush();
    groups.push({ kind: "single", item });
  }
  flush();

  return groups;
}

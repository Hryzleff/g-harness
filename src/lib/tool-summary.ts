import type { ToolCall } from "./types";

/**
 * The shell wrapper `pi` and the harness put around a command (`cd "C:/project"
 * && cargo test`) is noise in a one-line preview: ten calls then look identical
 * and the user cannot tell which command ran.
 *
 * A `cd` is stripped only when something follows it, because a bare `cd` is the
 * whole command.
 */
export function cleanCommand(command: string): string {
  let rest = command.trim();
  // The wrapper may chain several `cd`s; each one is checked against what is
  // left, so `cd a && cd b && npm test` becomes `npm test`.
  for (;;) {
    const match = /^cd\s+(?:"[^"]*"|'[^']*'|[^\s&|;]+)\s*(?:&&|;)\s*([\s\S]+)$/i.exec(rest);
    const next = match?.[1]?.trim();
    if (!next) return rest;
    rest = next;
  }
}

/** The payload a tool call runs: a shell command or a codemode script. */
export function commandOf(call: ToolCall): string | null {
  const args = (call.args ?? {}) as Record<string, unknown>;
  if (typeof args.command === "string" && args.command.trim()) {
    return cleanCommand(args.command);
  }
  if (typeof args.code === "string" && args.code.trim()) {
    return args.code.trim();
  }
  return null;
}

/** The first meaningful line of a multi-line payload, for a one-line row. */
export function firstLine(text: string, length = 96): string {
  const line =
    text
      .split("\n")
      .map((item) => item.trim())
      .find(Boolean) ??
    text.trim();
  return line.length > length ? `${line.slice(0, length).trimEnd()}…` : line;
}

function argsPreview(call: ToolCall): string {
  const args = (call.args ?? {}) as Record<string, unknown>;
  const parts: string[] = [];
  // A search is identified by its pattern; a file tool by its path.
  for (const key of ["pattern", "path", "file_path", "glob", "query", "url"]) {
    const value = args[key];
    if (typeof value === "string" && value.trim()) parts.push(value.trim());
    if (parts.length === 2) break;
  }
  if (parts.length > 0) return parts.join(" · ");
  return Object.keys(args).slice(0, 3).join(", ");
}

/**
 * One line that says what a call did: the command itself for `bash` and
 * `codemode`, the target for a file tool, the arguments for an MCP call.
 */
export function toolSummary(call: ToolCall): string {
  const payload = commandOf(call);
  if (payload) return firstLine(payload);
  return argsPreview(call);
}

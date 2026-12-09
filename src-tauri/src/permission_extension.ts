import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
import { existsSync, realpathSync } from "node:fs";
import path from "node:path";

// G Harness permission contour. The Rust bridge owns the allowlists and the
// execution mode; this extension enforces them before pi executes a tool.
const READ_TOOLS = new Set(["read", "grep", "find", "ls"]);
const WRITE_TOOLS = new Set(["edit", "write"]);
const BASH_TOOLS = new Set(["bash"]);
const MEMORY_TOOLS = new Set([
  "search_sessions",
  "mcp__harness_memory__search_sessions",
]);
const VALID_MODES = new Set(["readonly", "manual", "smart", "auto"]);
const pathImpl = process.platform === "win32" ? path.win32 : path.posix;

function readPathList(name: string): string[] {
  const raw = process.env[name];
  if (!raw) return [];
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter((value): value is string => typeof value === "string" && value.length > 0);
  } catch {
    return [];
  }
}

function stripLongPrefix(value: string): string {
  if (value.startsWith("\\\\?\\UNC\\")) return `\\\\${value.slice(8)}`;
  if (value.startsWith("\\\\?\\")) return value.slice(4);
  return value;
}

function normalize(value: string): string {
  return stripLongPrefix(pathImpl.resolve(value));
}

function pathKey(value: string): string {
  const normalized = normalize(value);
  return process.platform === "win32" ? normalized.toLowerCase() : normalized;
}

function within(root: string, target: string): boolean {
  const rootKey = pathKey(root);
  const targetKey = pathKey(target);
  if (rootKey === targetKey) return true;
  const separator = pathImpl.sep;
  return targetKey.startsWith(rootKey.endsWith(separator) ? rootKey : `${rootKey}${separator}`);
}

function canonicalTarget(cwd: string, raw: string): string {
  const absolute = pathImpl.isAbsolute(raw) ? raw : pathImpl.resolve(cwd, raw);
  if (existsSync(absolute)) return normalize(realpathSync(absolute));

  // A new file has no realpath yet. Resolve its nearest existing parent and
  // append the remainder, so a symlinked parent cannot hide an escape.
  const tail: string[] = [];
  let current = absolute;
  while (true) {
    const parent = pathImpl.dirname(current);
    if (parent === current) break;
    tail.unshift(pathImpl.basename(current));
    current = parent;
    if (existsSync(current)) break;
  }
  const base = existsSync(current) ? normalize(realpathSync(current)) : normalize(current);
  return pathImpl.resolve(base, ...tail);
}

function isMemoryTool(toolName: string): boolean {
  return MEMORY_TOOLS.has(toolName);
}

function isExternalMcp(toolName: string): boolean {
  return toolName.startsWith("mcp__") && !isMemoryTool(toolName);
}

function toolPathInputs(toolName: string, input: Record<string, unknown>): string[] | null {
  if (!READ_TOOLS.has(toolName) && !WRITE_TOOLS.has(toolName)) return [];
  const raw = input.path ?? input.file_path ?? input.filePath;
  if (typeof raw === "string") return [raw];
  if (raw !== undefined && raw !== null) return null;
  // grep/find/ls default to the current directory; read/write/edit require a path.
  return READ_TOOLS.has(toolName) ? ["."] : null;
}

function blocked(reason: string) {
  return { block: true, reason };
}

function preview(toolName: string, input: Record<string, unknown>): string {
  if (BASH_TOOLS.has(toolName)) {
    return `Command:\n${String(input.command ?? "")}`;
  }
  const target = input.path ?? input.file_path ?? input.filePath ?? ".";
  const payload = JSON.stringify(input ?? {});
  const bounded = payload.length > 1600 ? `${payload.slice(0, 1600)}...` : payload;
  return `Path: ${String(target)}\nArguments: ${bounded}`;
}

function looksLikeShellEscape(command: string): string | null {
  if (/(^|[\\/])\.\.([\\/]|$)/.test(command)) return "parent-directory traversal";
  if (/[A-Za-z]:[\\/]/.test(command)) return "absolute drive path";
  if (/\\\\[^\\]/.test(command)) return "UNC path";
  if (/(^|\s)~([\\/]|\s|$)/.test(command)) return "home-directory shorthand";
  if (/\$(HOME|USERPROFILE)|\$\{(HOME|USERPROFILE)\}/i.test(command)) return "home environment variable";
  if (/%USERPROFILE%/i.test(command)) return "home environment variable";
  return null;
}

export default function (pi: ExtensionAPI) {
  const mode = process.env.PI_HARNESS_EXECUTION_MODE ?? "smart";
  const writeRoots = readPathList("PI_HARNESS_WRITE_ROOTS");
  const readRoots = readPathList("PI_HARNESS_READ_ROOTS");
  const allowedFiles = readPathList("PI_HARNESS_ALLOWED_FILES");
  const denyRoots = readPathList("PI_HARNESS_DENY_ROOTS");

  function checkPaths(toolName: string, input: Record<string, unknown>) {
    const targets = toolPathInputs(toolName, input);
    if (targets === null) {
      return blocked(`Sandbox: ${toolName} requires an explicit path`);
    }
    const writable = WRITE_TOOLS.has(toolName);
    for (const raw of targets) {
      const target = canonicalTarget(process.cwd(), raw);
      if (denyRoots.some((root) => within(root, target))) {
        return blocked(`Sandbox denies runtime path: ${raw}`);
      }
      if (writable) {
        if (!writeRoots.some((root) => within(root, target))) {
          return blocked(`Sandbox denies write outside the project/workspace: ${raw}`);
        }
      } else if (!allowedFiles.some((file) => pathKey(file) === pathKey(target))) {
        if (!readRoots.some((root) => within(root, target))) {
          return blocked(`Sandbox denies read outside the project/workspace: ${raw}`);
        }
      }
    }
    return null;
  }

  pi.on("tool_call", async (event, ctx) => {
    const toolName = event.toolName;
    const input = (event.input ?? {}) as Record<string, unknown>;

    if (!VALID_MODES.has(mode)) {
      return blocked(`Unknown PI_HARNESS_EXECUTION_MODE: ${mode}`);
    }

    if (BASH_TOOLS.has(toolName)) {
      const command = String(input.command ?? "");
      const escape = looksLikeShellEscape(command);
      if (escape) return blocked(`Sandbox denies bash ${escape}`);
    }

    // Path containment runs before every mode check, including auto.
    const pathBlock = checkPaths(toolName, input);
    if (pathBlock) return pathBlock;

    if (WRITE_TOOLS.has(toolName) || BASH_TOOLS.has(toolName)) {
      if (mode === "readonly") {
        return blocked(`Readonly mode blocks ${toolName}`);
      }
    }

    if (mode === "auto") return undefined;

    const isRead = READ_TOOLS.has(toolName);
    const memory = isMemoryTool(toolName);

    if (mode === "smart" && (isRead || memory)) return undefined;
    if (mode === "readonly") {
      if (isRead || memory) return undefined;
      if (isExternalMcp(toolName)) {
        const confirmed = await ctx.ui.confirm(
          `Allow MCP tool: ${toolName}`,
          preview(toolName, input),
        );
        return confirmed ? undefined : blocked(`User rejected ${toolName}`);
      }
      return blocked(`Readonly mode blocks ${toolName}`);
    }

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

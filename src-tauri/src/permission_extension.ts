import {
  createBashToolDefinition,
  type BashSpawnContext,
  type ContextMessage,
  type ExtensionAPI,
  type ToolResultContent,
  type UpdateStepsInput,
} from "@earendil-works/pi-coding-agent";
import { Type } from "typebox";
import { existsSync, readFileSync, realpathSync, statSync, writeFileSync } from "node:fs";
import net from "node:net";
import path from "node:path";

// G Harness permission contour. The Rust bridge owns the allowlists and the
// execution mode; this extension enforces them before pi executes a tool.
const READ_TOOLS = new Set(["read", "grep", "find", "ls"]);
const WRITE_TOOLS = new Set(["edit", "write"]);
const RUN_BG_TASK_TOOL = "run_background_task";
const MANAGE_BG_TASK_TOOL = "manage_background_task";
const EXPLORE_TOOL = "explore";
const ASK_ORACLE_TOOL = "ask_oracle";
const SUBAGENT_TOOLS = new Set([EXPLORE_TOOL, ASK_ORACLE_TOOL]);
const SUBAGENT_DEPTH_ENV = "G_HARNESS_SUBAGENT_DEPTH";
const BASH_TOOLS = new Set(["bash", RUN_BG_TASK_TOOL]);
const CODEMODE_TOOL = "codemode";
const BG_PORT_ENV = "G_HARNESS_BG_PORT";
const BG_TOKEN_ENV = "G_HARNESS_BG_TOKEN";
// The checklist & preview tools. They only interact with the host UI (never
// mutate disk), so they are allowed in every mode without approval prompts.
const UPDATE_STEPS_TOOL = "update_steps";
export const SHOW_PREVIEW_TOOL = "show_preview";
const STEP_STATUSES = ["pending", "in_progress", "done", "failed", "skipped"] as const;
const MAX_STEPS = 12;
/**
 * How many other tool calls may pass before the reminder fires. The model is the
 * one who forgets to close a step, so the nudge travels with a tool result it
 * will read anyway instead of a separate message it can ignore.
 */
export const CHECKLIST_REMINDER_AFTER_CALLS = 10;
export const CHECKLIST_REMINDER =
  "[Checklist reminder: 10 tool calls since last update_steps — update completed step statuses before continuing.]";

export const HASHLINE_MAX_BYTES = 50 * 1024;
export const HASHLINE_DEFAULT_LIMIT = 2000;

export const LOOP_ERROR_THRESHOLD = 3;
export const LOOP_CONSECUTIVE_ERROR_THRESHOLD = 4;
export const LOOP_EDIT_THRASH_THRESHOLD = 4;
export const LOOP_DETECTOR_NUDGE =
  "[Loop detector: repeated failures or edits on the same target without progress — stop repeating the same action, inspect the error/file carefully, and change your strategy.]";
export const PRE_COMPLETION_VERIFICATION_NUDGE =
  "[Verification gate: all checklist steps were closed after modifying files without running a bash verification command (tests/build/lint). Verify your changes before reporting done, or confirm no automated check applies.]";

export const OBSERVATION_KEEP_RECENT = 14;
export const OBSERVATION_MIN_CHARS = 2_400;
export const OBSERVATION_TOTAL_BUDGET_CHARS = 32_000;
export const OBSERVATION_HEAD_LINES = 8;
export const OBSERVATION_TAIL_LINES = 4;
const OBSERVATION_MASK_PREFIX = "[Observation masked:";
const OBSERVATION_EXEMPT_TOOLS = new Set([
  UPDATE_STEPS_TOOL,
  SHOW_PREVIEW_TOOL,
  EXPLORE_TOOL,
  ASK_ORACLE_TOOL,
]);

function extractMessageText(content: ToolResultContent[] | string | undefined): string {
  if (typeof content === "string") return content;
  if (!Array.isArray(content)) return "";
  return content
    .filter((block) => block.type === "text" && typeof block.text === "string")
    .map((block) => block.text ?? "")
    .join("\n");
}

function buildMaskedObservation(toolName: string, text: string): string {
  const lines = text.split(/\r?\n/);
  const head = lines.slice(0, OBSERVATION_HEAD_LINES);
  const tail = lines.length > OBSERVATION_HEAD_LINES
    ? lines.slice(Math.max(OBSERVATION_HEAD_LINES, lines.length - OBSERVATION_TAIL_LINES))
    : [];
  const omitted = Math.max(0, lines.length - head.length - tail.length);
  const header = `${OBSERVATION_MASK_PREFIX} ${toolName} output (${lines.length} lines / ${text.length} chars; ${omitted} middle lines omitted — re-read if exact details are needed)]`;
  return tail.length > 0
    ? [header, ...head, "...", ...tail].join("\n")
    : [header, ...head].join("\n");
}

/**
 * Collapses bulky tool results older than `OBSERVATION_KEEP_RECENT` ONLY when
 * total tool-result volume exceeds `OBSERVATION_TOTAL_BUDGET_CHARS`, masking
 * oldest outputs first until context drops back within budget. This prevents
 * short/medium chains from losing `read` line:hash anchors or query data.
 */
export function maskOldObservations<T extends ContextMessage>(messages: T[]): {
  messages: T[];
  maskedCount: number;
} {
  const toolResultEntries: Array<{ idx: number; text: string; toolName: string }> = [];
  let totalChars = 0;
  for (let i = 0; i < messages.length; i += 1) {
    if (messages[i]?.role === "toolResult") {
      const msg = messages[i];
      const toolName = typeof msg.toolName === "string" && msg.toolName ? msg.toolName : "tool";
      const text = extractMessageText(msg.content);
      totalChars += text.length;
      toolResultEntries.push({ idx: i, text, toolName });
    }
  }
  if (
    toolResultEntries.length <= OBSERVATION_KEEP_RECENT ||
    totalChars <= OBSERVATION_TOTAL_BUDGET_CHARS
  ) {
    return { messages, maskedCount: 0 };
  }

  const candidates = toolResultEntries.slice(0, toolResultEntries.length - OBSERVATION_KEEP_RECENT);
  let cloned: T[] | null = null;
  let maskedCount = 0;
  let remainingChars = totalChars;

  for (const { idx, text, toolName } of candidates) {
    if (remainingChars <= OBSERVATION_TOTAL_BUDGET_CHARS) break;
    if (OBSERVATION_EXEMPT_TOOLS.has(toolName)) continue;

    if (text.length < OBSERVATION_MIN_CHARS || text.startsWith(OBSERVATION_MASK_PREFIX)) {
      continue;
    }

    const msg = messages[idx];
    const condensed = buildMaskedObservation(toolName, text);
    if (!cloned) cloned = [...messages];
    const nextContent =
      typeof msg.content === "string"
        ? condensed
        : [
            { type: "text", text: condensed },
            ...(Array.isArray(msg.content) ? msg.content.filter((block) => block.type !== "text") : []),
          ];
    cloned[idx] = { ...msg, content: nextContent };
    remainingChars -= Math.max(0, text.length - condensed.length);
    maskedCount += 1;
  }

  return { messages: cloned ?? messages, maskedCount };
}

const IMAGE_MIME_BY_EXT: Record<string, string> = {
  ".png": "image/png",
  ".jpg": "image/jpeg",
  ".jpeg": "image/jpeg",
  ".gif": "image/gif",
  ".webp": "image/webp",
};

/** Deterministic 2-hex-char FNV-1a anchor hash for a single line (trailing CR stripped). */
export function lineHash(line: string): string {
  const clean = line.replace(/\r$/, "");
  let hash = 0x811c9dc5;
  for (let i = 0; i < clean.length; i += 1) {
    hash ^= clean.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193) >>> 0;
  }
  return ((hash ^ (hash >>> 16)) & 0xff).toString(16).padStart(2, "0");
}

export function formatHashlines(lines: string[], startLine = 1): string {
  return lines.map((line, index) => `${startLine + index}:${lineHash(line)}|${line}`).join("\n");
}

export type HashlineAnchor = { line: number; hash: string };

export function parseAnchor(raw: string): HashlineAnchor | null {
  const match = /^(\d+):([0-9a-f]{2})$/.exec(raw.trim());
  if (!match) return null;
  const line = Number.parseInt(match[1], 10);
  if (!Number.isSafeInteger(line) || line < 1) return null;
  return { line, hash: match[2] };
}

export type HashlineEdit = {
  op: "replace" | "insert_after" | "delete";
  start: string;
  end?: string;
  content?: string;
};

function splitSourceLines(source: string): {
  lines: string[];
  eol: "\r\n" | "\n";
  hasTrailingNewline: boolean;
} {
  const eol: "\r\n" | "\n" = source.includes("\r\n") ? "\r\n" : "\n";
  const hasTrailingNewline = source.endsWith("\n");
  const normalized = source.replace(/\r\n/g, "\n");
  if (normalized === "") {
    return { lines: [], eol, hasTrailingNewline: false };
  }
  const body = hasTrailingNewline ? normalized.slice(0, -1) : normalized;
  return { lines: body.split("\n"), eol, hasTrailingNewline };
}

function snippetAround(lines: string[], centerLine: number): string {
  if (lines.length === 0) return "(empty file)";
  const from = Math.max(1, centerLine - 5);
  const to = Math.min(lines.length, centerLine + 5);
  return formatHashlines(lines.slice(from - 1, to), from);
}

type ValidatedEdit = {
  op: "replace" | "insert_after" | "delete";
  startLine: number;
  endLine: number;
  replacementLines: string[];
};

/**
 * Atomically validate and apply line:hash edits bottom-up.
 * Rejects stale/OOB anchors with a live ±5 line diagnostic snippet and rejects overlapping edits.
 */
export function applyHashlineEdits(
  source: string,
  edits: HashlineEdit[],
): { ok: true; content: string; preview: string } | { ok: false; error: string } {
  if (!Array.isArray(edits) || edits.length === 0) {
    return { ok: false, error: "edits must be a non-empty array" };
  }
  const { lines, eol, hasTrailingNewline } = splitSourceLines(source);
  const validated: ValidatedEdit[] = [];

  for (let i = 0; i < edits.length; i += 1) {
    const edit = edits[i];
    if (!edit || (edit.op !== "replace" && edit.op !== "insert_after" && edit.op !== "delete")) {
      return { ok: false, error: `Edit #${i + 1}: unknown op` };
    }
    const startAnchor = typeof edit.start === "string" ? parseAnchor(edit.start) : null;
    if (!startAnchor) {
      return {
        ok: false,
        error: `Edit #${i + 1}: invalid start anchor ${JSON.stringify(edit.start)} (expected "<line>:<2-hex>", e.g. "12:4f")`,
      };
    }
    if (edit.op === "insert_after" && edit.end !== undefined) {
      return { ok: false, error: `Edit #${i + 1}: insert_after must not specify end` };
    }
    if ((edit.op === "replace" || edit.op === "insert_after") && typeof edit.content !== "string") {
      return { ok: false, error: `Edit #${i + 1}: ${edit.op} requires string content` };
    }

    let endAnchor = startAnchor;
    if (edit.end !== undefined) {
      const parsedEnd = parseAnchor(edit.end);
      if (!parsedEnd) {
        return {
          ok: false,
          error: `Edit #${i + 1}: invalid end anchor ${JSON.stringify(edit.end)} (expected "<line>:<2-hex>")`,
        };
      }
      endAnchor = parsedEnd;
    }

    if (endAnchor.line < startAnchor.line) {
      return {
        ok: false,
        error: `Edit #${i + 1}: end line ${endAnchor.line} is before start line ${startAnchor.line}`,
      };
    }

    if (startAnchor.line > lines.length) {
      return {
        ok: false,
        error: `Anchor mismatch at ${edit.start} (file has ${lines.length} lines). Current file lines:\n${snippetAround(lines, lines.length)}`,
      };
    }
    const actualStartHash = lineHash(lines[startAnchor.line - 1]);
    if (actualStartHash !== startAnchor.hash) {
      return {
        ok: false,
        error: `Anchor mismatch at ${edit.start} (expected ${startAnchor.hash}, got ${actualStartHash}). Current file lines:\n${snippetAround(lines, startAnchor.line)}`,
      };
    }

    if (endAnchor.line > lines.length) {
      return {
        ok: false,
        error: `Anchor mismatch at ${edit.end} (file has ${lines.length} lines). Current file lines:\n${snippetAround(lines, lines.length)}`,
      };
    }
    const actualEndHash = lineHash(lines[endAnchor.line - 1]);
    if (actualEndHash !== endAnchor.hash) {
      return {
        ok: false,
        error: `Anchor mismatch at ${edit.end} (expected ${endAnchor.hash}, got ${actualEndHash}). Current file lines:\n${snippetAround(lines, endAnchor.line)}`,
      };
    }

    const replacementLines =
      edit.op === "delete" ? [] : (edit.content ?? "").replace(/\r\n/g, "\n").split("\n");

    validated.push({
      op: edit.op,
      startLine: startAnchor.line,
      endLine: endAnchor.line,
      replacementLines,
    });
  }

  // Reject overlapping edits and ambiguous insert_after + replace/delete on the same line.
  const insertLines = new Set<number>();
  const spanEdits = validated.filter((item) => item.op !== "insert_after");
  for (const item of validated) {
    if (item.op !== "insert_after") continue;
    if (insertLines.has(item.startLine)) {
      return {
        ok: false,
        error: `Overlapping edits: multiple insert_after operations at line ${item.startLine}`,
      };
    }
    insertLines.add(item.startLine);
    for (const span of spanEdits) {
      if (item.startLine >= span.startLine && item.startLine <= span.endLine) {
        return {
          ok: false,
          error: `Overlapping edits: insert_after at line ${item.startLine} conflicts with ${span.op} on lines ${span.startLine}-${span.endLine}`,
        };
      }
    }
  }
  const sortedSpans = [...spanEdits].sort((a, b) => a.startLine - b.startLine);
  for (let i = 1; i < sortedSpans.length; i += 1) {
    if (sortedSpans[i].startLine <= sortedSpans[i - 1].endLine) {
      return {
        ok: false,
        error: `Overlapping edits: lines ${sortedSpans[i - 1].startLine}-${sortedSpans[i - 1].endLine} and ${sortedSpans[i].startLine}-${sortedSpans[i].endLine}`,
      };
    }
  }

  // Apply bottom-up so earlier line indices remain stable.
  const ordered = [...validated].sort((a, b) => b.startLine - a.startLine);
  const result = [...lines];
  const editedRegions: Array<{ start: number; end: number }> = [];

  for (const item of ordered) {
    if (item.op === "insert_after") {
      result.splice(item.startLine, 0, ...item.replacementLines);
      const delta = item.replacementLines.length;
      for (const reg of editedRegions) {
        reg.start += delta;
        reg.end += delta;
      }
      editedRegions.push({
        start: Math.max(1, item.startLine),
        end: Math.min(result.length, item.startLine + item.replacementLines.length),
      });
    } else {
      const removeCount = item.endLine - item.startLine + 1;
      result.splice(item.startLine - 1, removeCount, ...item.replacementLines);
      const delta = item.replacementLines.length - removeCount;
      for (const reg of editedRegions) {
        reg.start += delta;
        reg.end += delta;
      }
      const regionEnd =
        item.replacementLines.length > 0
          ? item.startLine + item.replacementLines.length - 1
          : Math.min(result.length, item.startLine);
      editedRegions.push({
        start: Math.max(1, item.startLine),
        end: Math.max(1, Math.min(result.length, regionEnd)),
      });
    }
  }

  const keepTrailing = result.length > 0 && (hasTrailingNewline || source === "");
  const content = result.length === 0 ? "" : result.join(eol) + (keepTrailing ? eol : "");

  // Build concise merged ±2 context preview capped at ~80 lines.
  const previewWindows = editedRegions
    .map((reg) => ({
      from: Math.max(1, reg.start - 2),
      to: Math.min(result.length, reg.end + 2),
    }))
    .filter((win) => win.from <= win.to)
    .sort((a, b) => a.from - b.from);

  const merged: Array<{ from: number; to: number }> = [];
  for (const win of previewWindows) {
    const prev = merged[merged.length - 1];
    if (prev && win.from <= prev.to + 1) {
      prev.to = Math.max(prev.to, win.to);
    } else {
      merged.push({ ...win });
    }
  }

  const previewChunks: string[] = [];
  let remainingPreviewLines = 80;
  for (const win of merged) {
    if (remainingPreviewLines <= 0) break;
    const cappedTo = Math.min(win.to, win.from + remainingPreviewLines - 1);
    previewChunks.push(formatHashlines(result.slice(win.from - 1, cappedTo), win.from));
    remainingPreviewLines -= cappedTo - win.from + 1;
  }
  const preview =
    result.length === 0
      ? "(file is now empty)"
      : previewChunks.join("\n...\n");

  return { ok: true, content, preview };
}

/** The two statuses that mean the checklist is still in flight. */
const OPEN_STEP_STATUSES = new Set(["pending", "in_progress"]);
const MEMORY_TOOLS = new Set([
  "search_sessions",
  "mcp__harness_memory__search_sessions",
]);
const OFFICE_READ_TOOLS = new Set([
  "inspect_document",
  "query_table",
  "mcp__harness_office__inspect_document",
  "mcp__harness_office__query_table",
]);
const OFFICE_WRITE_TOOLS = new Set([
  "write_xlsx",
  "write_docx",
  "unmask_file",
  "mcp__harness_office__write_xlsx",
  "mcp__harness_office__write_docx",
  "mcp__harness_office__unmask_file",
]);
const VALID_MODES = new Set(["readonly", "manual", "smart", "auto"]);
const SANDBOX_FILE_ENV = "PI_HARNESS_SANDBOX_FILE";
const pathImpl = process.platform === "win32" ? path.win32 : path.posix;

const STRIPPED_BASH_ENV_PREFIXES = ["PI_", "G_HARNESS_"] as const;
const STRIPPED_BASH_API_KEYS = new Set([
  "OPENAI_API_KEY",
  "ANTHROPIC_API_KEY",
  "GEMINI_API_KEY",
  "GOOGLE_API_KEY",
  "OPENROUTER_API_KEY",
  "GROQ_API_KEY",
  "MISTRAL_API_KEY",
  "XAI_API_KEY",
  "DEEPSEEK_API_KEY",
  "VOYAGE_API_KEY",
  "AZURE_OPENAI_API_KEY",
  "TOGETHER_API_KEY",
  "FIREWORKS_API_KEY",
  "COHERE_API_KEY",
  "CEREBRAS_API_KEY",
  "PERPLEXITY_API_KEY",
]);

function hasPiPathSegment(entry: string): boolean {
  return entry
    .split(/[\\/]+/)
    .some((segment) => segment.toLowerCase() === ".pi");
}

/**
 * Strips internal engine (`PI_*`), harness IPC (`G_HARNESS_*`), and LLM API key
 * environment variables from every `bash` child process, and removes internal
 * runtime/agent and `.pi` directories from `PATH`.
 */
export function sanitizeBashSpawnContext(
  context: BashSpawnContext,
  extraDenyRoots?: string[],
): BashSpawnContext {
  const cleanEnv: Record<string, string | undefined> = {};
  for (const [key, value] of Object.entries(context.env)) {
    const upper = key.toUpperCase();
    if (STRIPPED_BASH_ENV_PREFIXES.some((prefix) => upper.startsWith(prefix))) {
      continue;
    }
    if (STRIPPED_BASH_API_KEYS.has(upper)) {
      continue;
    }
    cleanEnv[key] = value;
  }

  const forbiddenRoots: string[] = [...(extraDenyRoots ?? readSandbox()?.denyRoots ?? [])];
  const agentDir = context.env.PI_CODING_AGENT_DIR ?? process.env.PI_CODING_AGENT_DIR;
  if (agentDir && agentDir.trim().length > 0) {
    forbiddenRoots.push(agentDir);
  }

  const pathKeyName = Object.keys(cleanEnv).find((k) => k.toLowerCase() === "path");
  const rawPath = pathKeyName ? cleanEnv[pathKeyName] : undefined;
  if (pathKeyName && typeof rawPath === "string" && rawPath.length > 0) {
    const filtered = rawPath
      .split(pathImpl.delimiter)
      .filter((entry) => {
        const unquoted = entry.trim().replace(/^"(.*)"$/, "$1");
        if (!unquoted) return false;
        if (hasPiPathSegment(unquoted)) return false;
        return !forbiddenRoots.some((root) => within(root, unquoted));
      })
      .join(pathImpl.delimiter);
    cleanEnv[pathKeyName] = filtered;
  }

  return {
    ...context,
    env: cleanEnv,
  };
}

type SandboxConfig = {
  executionMode: string;
  writeRoots: string[];
  readRoots: string[];
  allowedFiles: string[];
  denyRoots: string[];
  sessionId: string;
  approvedScopes: string[];
  toolAllowlist?: string[];
  allowBash?: boolean;
  expiresAt?: string;
};

function toolMatchesPattern(toolName: string, pattern: string): boolean {
  const trimmed = pattern.trim();
  if (!trimmed) return false;
  if (trimmed === "*") return true;
  if (trimmed.endsWith("*")) {
    return toolName.startsWith(trimmed.slice(0, -1));
  }
  return toolName === trimmed;
}

/**
 * Enforces capability-envelope v2 gates (`expiresAt`, `allowBash`, and
 * `toolAllowlist`) fail-closed across every execution mode, including `auto`.
 */
export function checkEnvelopeToolGate(
  toolName: string,
  sandbox: SandboxConfig,
  nowMs: number = Date.now(),
): { block: boolean; reason: string } | null {
  if (typeof sandbox.expiresAt === "string" && sandbox.expiresAt.trim().length > 0) {
    const expiryMs = Date.parse(sandbox.expiresAt.trim());
    if (Number.isNaN(expiryMs)) {
      return blocked(`Sandbox envelope has malformed expiresAt timestamp: ${sandbox.expiresAt}`);
    }
    if (nowMs >= expiryMs) {
      return blocked(`Sandbox capability envelope expired at ${sandbox.expiresAt}`);
    }
  }
  if (sandbox.allowBash === false && BASH_TOOLS.has(toolName)) {
    return blocked("Sandbox capability envelope forbids bash execution");
  }
  if (sandbox.toolAllowlist !== undefined) {
    const allowed = sandbox.toolAllowlist.some((pattern) =>
      toolMatchesPattern(toolName, pattern),
    );
    if (!allowed) {
      return blocked(`Sandbox capability envelope denies tool: ${toolName}`);
    }
  }
  return null;
}

type ChecklistStep = { title: string; status: string };

/**
 * The checklist out of an `update_steps` result. A malformed argument keeps the
 * previous checklist: a broken report is not a checklist reset.
 */
function checklistFrom(input: unknown): ChecklistStep[] | null {
  if (typeof input !== "object" || input === null) return null;
  const steps = (input as Record<string, unknown>).steps;
  if (!Array.isArray(steps)) return null;
  const parsed: ChecklistStep[] = [];
  for (const step of steps) {
    if (typeof step !== "object" || step === null) return null;
    const { title, status } = step as Record<string, unknown>;
    if (typeof title !== "string" || typeof status !== "string") return null;
    parsed.push({ title, status });
  }
  return parsed;
}

function hasOpenSteps(steps: ChecklistStep[]): boolean {
  return steps.some((step) => OPEN_STEP_STATUSES.has(step.status));
}

function stringList(value: unknown): string[] | null {
  if (!Array.isArray(value)) return null;
  const list = value.filter(
    (item): item is string => typeof item === "string" && item.length > 0,
  );
  return list.length === value.length ? list : null;
}

/** Re-read on every tool call: the Rust bridge rewrites it before each turn and on live mode switches. */
function readSandbox(): SandboxConfig | null {
  const file = process.env[SANDBOX_FILE_ENV];
  if (!file) return null;
  try {
    const parsed = JSON.parse(readFileSync(file, "utf8")) as Record<string, unknown>;
    const executionMode = typeof parsed.executionMode === "string" ? parsed.executionMode : null;
    const writeRoots = stringList(parsed.writeRoots);
    const readRoots = stringList(parsed.readRoots);
    const allowedFiles = stringList(parsed.allowedFiles);
    const denyRoots = stringList(parsed.denyRoots);
    const sessionId = typeof parsed.sessionId === "string" ? parsed.sessionId : "";
    const approvedScopes = stringList(parsed.approvedScopes) ?? [];
    if (!executionMode || !writeRoots || !readRoots || !allowedFiles || !denyRoots) return null;

    let toolAllowlist: string[] | undefined;
    if (parsed.toolAllowlist !== undefined && parsed.toolAllowlist !== null) {
      const parsedAllowlist = stringList(parsed.toolAllowlist);
      if (!parsedAllowlist) return null;
      toolAllowlist = parsedAllowlist;
    }

    let allowBash: boolean | undefined;
    if (parsed.allowBash !== undefined && parsed.allowBash !== null) {
      if (typeof parsed.allowBash !== "boolean") return null;
      allowBash = parsed.allowBash;
    }

    let expiresAt: string | undefined;
    if (parsed.expiresAt !== undefined && parsed.expiresAt !== null) {
      if (typeof parsed.expiresAt !== "string") return null;
      expiresAt = parsed.expiresAt;
    }

    return {
      executionMode,
      writeRoots,
      readRoots,
      allowedFiles,
      denyRoots,
      sessionId,
      approvedScopes,
      toolAllowlist,
      allowBash,
      expiresAt,
    };
  } catch {
    return null;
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

function isOfficeReadTool(toolName: string): boolean {
  return OFFICE_READ_TOOLS.has(toolName);
}

function isOfficeWriteTool(toolName: string): boolean {
  return OFFICE_WRITE_TOOLS.has(toolName);
}

function isExternalMcp(toolName: string): boolean {
  return (
    toolName.startsWith("mcp__") &&
    !isMemoryTool(toolName) &&
    !isOfficeReadTool(toolName) &&
    !isOfficeWriteTool(toolName)
  );
}

function toolPathInputs(toolName: string, input: Record<string, unknown>): string[] | null {
  if (isOfficeReadTool(toolName)) {
    const raw = input.path;
    return typeof raw === "string" && raw.trim().length > 0 ? [raw] : null;
  }
  if (isOfficeWriteTool(toolName)) {
    const paths: string[] = [];
    if (typeof input.outputPath === "string" && input.outputPath.trim().length > 0) {
      paths.push(input.outputPath);
    }
    if (typeof input.inputPath === "string" && input.inputPath.trim().length > 0) {
      paths.push(input.inputPath);
    }
    return paths.length > 0 ? paths : null;
  }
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

async function fetchPostEditDiagnostics(fullPath: string): Promise<string | null> {
  try {
    const data = (await callBgIpc(
      { action: "diagnostics", path: fullPath },
      6_000,
    )) as { diagnostics?: unknown } | null;
    if (data && typeof data.diagnostics === "string" && data.diagnostics.trim().length > 0) {
      return data.diagnostics.trim();
    }
    return null;
  } catch {
    return null;
  }
}

function callBgIpc(payload: Record<string, unknown>, timeoutMs = 10_000): Promise<unknown> {
  const rawPort = process.env[BG_PORT_ENV];
  const token = process.env[BG_TOKEN_ENV];
  const port = rawPort ? Number.parseInt(rawPort, 10) : NaN;
  if (!Number.isFinite(port) || port <= 0 || !token) {
    return Promise.reject(new Error("Background task service is not configured for this session"));
  }
  const sandbox = readSandbox();
  const sessionId = sandbox?.sessionId?.trim();
  if (!sessionId) {
    return Promise.reject(new Error("Background task service could not determine sessionId"));
  }

  return new Promise((resolve, reject) => {
    const socket = net.createConnection({ host: "127.0.0.1", port });
    let buffer = "";
    let settled = false;
    const finish = (err: Error | null, data?: unknown) => {
      if (settled) return;
      settled = true;
      socket.destroy();
      if (err) reject(err);
      else resolve(data);
    };

    socket.setTimeout(timeoutMs, () => {
      finish(new Error("Host IPC timed out"));
    });
    socket.on("error", (err) => finish(err));
    socket.on("connect", () => {
      socket.write(`${JSON.stringify({ token, sessionId, ...payload })}\n`);
    });
    socket.on("data", (chunk) => {
      buffer += chunk.toString("utf8");
      const newline = buffer.indexOf("\n");
      if (newline === -1) return;
      const line = buffer.slice(0, newline).trim();
      try {
        const parsed = JSON.parse(line) as { ok?: boolean; data?: unknown; error?: string };
        if (parsed.ok) finish(null, parsed.data);
        else finish(new Error(parsed.error || "Background task request failed"));
      } catch (err) {
        finish(err instanceof Error ? err : new Error(String(err)));
      }
    });
    socket.on("end", () => {
      if (!settled) {
        finish(new Error("Background task IPC closed before replying"));
      }
    });
  });
}

function truncatePreviewLines(text: string, maxLines = 12, maxChars = 900): string {
  const lines = text.split(/\r?\n/);
  const kept: string[] = [];
  let chars = 0;
  for (const line of lines) {
    if (kept.length >= maxLines || chars + line.length > maxChars) {
      const remaining = lines.length - kept.length;
      if (remaining > 0) kept.push(`… (+${remaining} more lines)`);
      break;
    }
    kept.push(line);
    chars += line.length + 1;
  }
  return kept.join("\n");
}

export function preview(toolName: string, input: Record<string, unknown>): string {
  if (BASH_TOOLS.has(toolName)) {
    return `Command:\n${String(input.command ?? "")}`;
  }
  const rawTarget = input.path ?? input.file_path ?? input.filePath ?? input.outputPath;
  const target = typeof rawTarget === "string" && rawTarget.trim() ? rawTarget.trim() : null;

  if (toolName === "write" && typeof input.content === "string") {
    const content = input.content;
    const totalLines = content.length === 0 ? 0 : content.split(/\r?\n/).length;
    const header = `Path: ${target ?? "."} (${totalLines} lines)`;
    const body = truncatePreviewLines(content);
    return body ? `${header}\n${body}` : header;
  }

  if (toolName === "edit") {
    const header = `Path: ${target ?? "."}`;
    if (Array.isArray(input.edits) && input.edits.length > 0) {
      const parts = input.edits.slice(0, 6).map((item) => {
        const rec = (item && typeof item === "object" ? item : {}) as Record<string, unknown>;
        const op = String(rec.op ?? "edit");
        const range = rec.end
          ? `${String(rec.start ?? "")}..${String(rec.end)}`
          : String(rec.start ?? "");
        const body =
          typeof rec.content === "string" && rec.content.length > 0
            ? `\n${truncatePreviewLines(rec.content, 5, 300)}`
            : "";
        return `${op} ${range}${body}`.trim();
      });
      if (input.edits.length > 6) parts.push(`… (+${input.edits.length - 6} more edits)`);
      return `${header}\n${parts.join("\n")}`;
    }
    if (typeof input.newText === "string" || typeof input.oldText === "string") {
      const chunks = [header];
      if (typeof input.oldText === "string" && input.oldText) {
        chunks.push(`- ${truncatePreviewLines(input.oldText, 4, 280)}`);
      }
      if (typeof input.newText === "string" && input.newText) {
        chunks.push(`+ ${truncatePreviewLines(input.newText, 6, 400)}`);
      }
      return chunks.join("\n");
    }
  }

  const pretty = JSON.stringify(input ?? {}, null, 2);
  const bounded = pretty.length > 1200 ? `${pretty.slice(0, 1200)}\n… [truncated]` : pretty;
  return target ? `Path: ${target}\n${bounded}` : bounded;
}

/**
 * The codemode tool input is `{ code }`; a raw string is accepted too because
 * capable models can emit the script as unescaped text. The confirmation must
 * show the script itself, never its JSON-escaped one-line form.
 */
function codemodePreview(input: unknown): string {
  const source =
    typeof input === "string"
      ? input
      : typeof (input as Record<string, unknown> | null)?.code === "string"
        ? String((input as Record<string, unknown>).code)
        : JSON.stringify(input ?? {});
  const bounded = source.length > 2400 ? `${source.slice(0, 2400)}\n... [truncated]` : source;
  return `JavaScript:\n${bounded}`;
}

export function approvalScopeFor(toolName: string): string {
  if (WRITE_TOOLS.has(toolName) || isOfficeWriteTool(toolName)) return "writes";
  if (BASH_TOOLS.has(toolName)) return "bash";
  if (isExternalMcp(toolName)) {
    const rest = toolName.slice("mcp__".length);
    const sep = rest.indexOf("__");
    const server = sep > 0 ? rest.slice(0, sep) : rest;
    return `mcp:${server}`;
  }
  return `tool:${toolName}`;
}

const READONLY_GIT_SUBCOMMANDS = new Set([
  "status",
  "diff",
  "log",
  "show",
  "rev-parse",
  "ls-files",
  "describe",
  "shortlog",
  "blame",
]);

const READONLY_BASH_COMMANDS = new Set([
  "ls",
  "dir",
  "pwd",
  "which",
  "where",
  "whoami",
  "uname",
  "cat",
  "type",
  "head",
  "tail",
  "wc",
  "stat",
  "file",
  "tree",
  "rg",
  "grep",
  "findstr",
  "fd",
  "du",
  "df",
]);

const READONLY_PIPE_FILTERS = new Set([
  "head",
  "tail",
  "wc",
  "sort",
  "uniq",
  "cut",
  "tr",
  "grep",
  "rg",
  "findstr",
  "select-object",
  "measure-object",
]);

const VERSION_PROBE_TOOLS = new Set([
  "node",
  "npm",
  "npx",
  "pnpm",
  "yarn",
  "bun",
  "python",
  "python3",
  "pip",
  "pip3",
  "rustc",
  "cargo",
  "go",
  "java",
  "javac",
  "tsc",
  "git",
  "pytest",
  "vitest",
]);

/**
 * Returns true ONLY for strictly read-only inspection shell commands with no
 * chaining, redirection, command substitution, or mutating flags. Used in
 * `smart` mode to avoid interrupting long chains on `git status`, `rg`, etc.
 */
export function isSafeReadOnlyBash(command: string): boolean {
  const trimmed = command.trim();
  if (!trimmed) return false;
  // Reject newlines, chaining, redirection, backgrounding, or subshell expansion.
  if (/[\r\n;&<>`]|\$\(|\|\|/.test(trimmed)) return false;

  const stages = trimmed.split("|").map((part) => part.trim());
  if (stages.some((part) => part.length === 0)) return false;

  for (let i = 0; i < stages.length; i += 1) {
    const tokens = stages[i].split(/\s+/);
    const bin = (tokens[0] ?? "").toLowerCase();
    if (!bin) return false;

    if (i > 0) {
      if (!READONLY_PIPE_FILTERS.has(bin)) return false;
      continue;
    }

    if (
      tokens.length === 2 &&
      VERSION_PROBE_TOOLS.has(bin) &&
      (tokens[1] === "--version" || tokens[1] === "-v" || tokens[1] === "-V")
    ) {
      continue;
    }

    if (bin === "git") {
      const sub = (tokens[1] ?? "").toLowerCase();
      if (READONLY_GIT_SUBCOMMANDS.has(sub)) continue;
      if (sub === "branch") {
        const rest = tokens.slice(2);
        const safeBranchFlags = rest.every(
          (arg) =>
            arg === "-a" ||
            arg === "--all" ||
            arg === "-r" ||
            arg === "--remotes" ||
            arg === "-v" ||
            arg === "-vv" ||
            arg === "--list" ||
            arg === "--show-current",
        );
        if (safeBranchFlags) continue;
      }
      if (sub === "remote" && tokens.length <= 3 && (!tokens[2] || tokens[2] === "-v")) {
        continue;
      }
      return false;
    }

    if (bin === "find") {
      const hasMutator = tokens
        .slice(1)
        .some((arg) => /^-?(exec|execdir|ok|okdir|delete|fls|fprint)/i.test(arg));
      if (!hasMutator) continue;
      return false;
    }

    if (READONLY_BASH_COMMANDS.has(bin)) continue;
    return false;
  }

  return true;
}

export function looksLikeShellEscape(
  command: string,
  sandbox?: Pick<SandboxConfig, "readRoots" | "writeRoots" | "allowedFiles" | "denyRoots">,
): string | null {
  if (/(^|[\s"'\\/])\.\.([\\/\s"']|$)/.test(command)) return "parent-directory traversal";
  if (/\\\\[^\\]/.test(command)) return "UNC path";
  if (/(^|\s)~([\\/]|\s|$)/.test(command)) return "home-directory shorthand";
  if (/\$(HOME|USERPROFILE)|\$\{(HOME|USERPROFILE)\}/i.test(command)) return "home environment variable";
  if (/%USERPROFILE%/i.test(command)) return "home environment variable";

  const drivePattern = /(?:^|[\s"'=(;])([A-Za-z]:[\\/][^"'\s;|&<>()]*)/g;
  let match: RegExpExecArray | null;
  while ((match = drivePattern.exec(command)) !== null) {
    const rawPath = match[1];
    if (!sandbox || process.platform !== "win32") return "absolute drive path";
    const resolved = canonicalTarget(process.cwd(), rawPath);
    if (sandbox.denyRoots.some((root) => within(root, resolved))) {
      return "runtime path";
    }
    const allowed =
      sandbox.readRoots.some((root) => within(root, resolved)) ||
      sandbox.writeRoots.some((root) => within(root, resolved)) ||
      sandbox.allowedFiles.some((file) => pathKey(file) === pathKey(resolved));
    if (!allowed) return "absolute drive path";
  }

  if (sandbox && sandbox.denyRoots.length > 0) {
    const posixPattern = /(?:^|[\s"'=(;])(\/[^"'\s;|&<>()]*)/g;
    while ((match = posixPattern.exec(command)) !== null) {
      const resolved = canonicalTarget(process.cwd(), match[1]);
      if (sandbox.denyRoots.some((root) => within(root, resolved))) {
        return "runtime path";
      }
    }
  }
  return null;
}

function targetKey(toolName: string, input: unknown): string {
  if (typeof input !== "object" || input === null) return "";
  const record = input as Record<string, unknown>;
  if (BASH_TOOLS.has(toolName)) {
    return String(record.command ?? "").trim().slice(0, 80);
  }
  const rawPath = record.path ?? record.file_path ?? record.filePath ?? record.outputPath;
  if (typeof rawPath === "string" && rawPath.trim().length > 0) {
    return pathKey(canonicalTarget(process.cwd(), rawPath.trim()));
  }
  return "";
}

export default function (pi: ExtensionAPI) {
  // Per-run checklist, loop-detection, and pre-completion verification state.
  // `agent_start` resets everything so no state leaks across prompts.
  let checklist: ChecklistStep[] = [];
  let checklistReported = false;
  let otherCallsSinceUpdate = 0;
  let consecutiveErrors = 0;
  let lastErrorKey = "";
  let sameErrorStreak = 0;
  let lastWriteTarget = "";
  let sameWriteTargetStreak = 0;
  let mutatedFiles = new Set<string>();
  let verifiedAfterMutation = false;
  let verificationGateFired = false;

  pi.on("context", (event) => {
    const res = maskOldObservations(event.messages ?? []);
    return res.maskedCount > 0 ? { messages: res.messages } : undefined;
  });

  pi.on("agent_start", () => {
    checklist = [];
    checklistReported = false;
    otherCallsSinceUpdate = 0;
    consecutiveErrors = 0;
    lastErrorKey = "";
    sameErrorStreak = 0;
    lastWriteTarget = "";
    sameWriteTargetStreak = 0;
    mutatedFiles = new Set<string>();
    verifiedAfterMutation = false;
    verificationGateFired = false;
  });

  pi.on("tool_result", (event) => {
    const nudges: string[] = [];

    if (event.toolName === UPDATE_STEPS_TOOL) {
      const reported = checklistFrom(event.input);
      if (reported === null) return undefined;
      checklist = reported;
      checklistReported = true;
      otherCallsSinceUpdate = 0;

      if (!hasOpenSteps(reported) && mutatedFiles.size > 0 && !verifiedAfterMutation && !verificationGateFired) {
        verificationGateFired = true;
        nudges.push(PRE_COMPLETION_VERIFICATION_NUDGE);
      }
      if (nudges.length === 0) return undefined;
      return {
        content: [...event.content, ...nudges.map((text) => ({ type: "text" as const, text }))],
      };
    }

    otherCallsSinceUpdate += 1;
    if (
      checklistReported &&
      otherCallsSinceUpdate >= CHECKLIST_REMINDER_AFTER_CALLS &&
      hasOpenSteps(checklist)
    ) {
      // Reset instead of latching: the model gets another window of calls before
      // the next nudge, so a forgetful turn is not buried in reminders.
      otherCallsSinceUpdate = 0;
      nudges.push(CHECKLIST_REMINDER);
    }

    if (event.isError) {
      consecutiveErrors += 1;
      const key = `${event.toolName}:${targetKey(event.toolName, event.input)}`;
      sameErrorStreak = key === lastErrorKey ? sameErrorStreak + 1 : 1;
      lastErrorKey = key;
      if (
        sameErrorStreak >= LOOP_ERROR_THRESHOLD ||
        consecutiveErrors >= LOOP_CONSECUTIVE_ERROR_THRESHOLD
      ) {
        nudges.push(LOOP_DETECTOR_NUDGE);
        consecutiveErrors = 0;
        sameErrorStreak = 0;
        lastErrorKey = "";
      }
    } else {
      consecutiveErrors = 0;
      sameErrorStreak = 0;
      lastErrorKey = "";

      if (WRITE_TOOLS.has(event.toolName) || isOfficeWriteTool(event.toolName)) {
        const target = targetKey(event.toolName, event.input);
        if (target) mutatedFiles.add(target);
        verifiedAfterMutation = false;
        verificationGateFired = false;
        sameWriteTargetStreak = target && target === lastWriteTarget ? sameWriteTargetStreak + 1 : 1;
        lastWriteTarget = target;
        if (sameWriteTargetStreak >= LOOP_EDIT_THRASH_THRESHOLD) {
          nudges.push(LOOP_DETECTOR_NUDGE);
          sameWriteTargetStreak = 0;
        }
      } else {
        sameWriteTargetStreak = 0;
        lastWriteTarget = "";
        if (event.toolName === "bash" && mutatedFiles.size > 0) {
          verifiedAfterMutation = true;
        }
      }
    }

    if (nudges.length === 0) return undefined;
    return {
      content: [...event.content, ...nudges.map((text) => ({ type: "text" as const, text }))],
    };
  });

  pi.registerTool(
    createBashToolDefinition(process.cwd(), {
      exposeSessionEnvironment: false,
      spawnHook: (context) => sanitizeBashSpawnContext(context),
    }),
  );

  pi.registerTool<{ path: string; offset?: number; limit?: number }>({
    name: "read",
    label: "Read",
    description:
      "Read a text file with line:hash anchors (or read an image file). Each line is formatted as <line>:<2-hex>|<content>.",
    promptSnippet: "Read a file with line:hash anchors (or view an image)",
    promptGuidelines: [
      "Each text line is prefixed with line:hash| (e.g. 12:4f|code). Pass those exact line:hash anchors to edit.",
    ],
    parameters: Type.Object({
      path: Type.String({ description: "Path to the file to read" }),
      offset: Type.Optional(Type.Number({ minimum: 1, description: "1-based starting line" })),
      limit: Type.Optional(Type.Number({ minimum: 1, description: "Maximum number of lines to read" })),
    }),
    async execute(_toolCallId, params) {
      const fullPath = canonicalTarget(process.cwd(), params.path);
      if (!existsSync(fullPath)) {
        throw new Error(`File not found: ${params.path}`);
      }
      if (statSync(fullPath).isDirectory()) {
        throw new Error(`Path is a directory, use ls instead: ${params.path}`);
      }

      const ext = pathImpl.extname(fullPath).toLowerCase();
      const mimeType = IMAGE_MIME_BY_EXT[ext];
      const buf = readFileSync(fullPath);
      if (mimeType) {
        return {
          content: [{ type: "image", data: buf.toString("base64"), mimeType }],
          details: { path: params.path },
        };
      }

      const probeLen = Math.min(buf.length, 8192);
      for (let i = 0; i < probeLen; i += 1) {
        if (buf[i] === 0) {
          throw new Error(`Cannot read binary file as text: ${params.path}`);
        }
      }

      const text = buf.toString("utf8");
      const { lines } = splitSourceLines(text);
      const totalLines = lines.length;
      if (totalLines === 0) {
        return {
          content: [{ type: "text", text: "(empty file)" }],
          details: { path: params.path, totalLines: 0 },
        };
      }

      const startIdx = Math.max(0, Math.floor((params.offset ?? 1) - 1));
      if (startIdx >= totalLines) {
        throw new Error(`Offset ${startIdx + 1} exceeds file length (${totalLines} lines)`);
      }
      const maxLines = Math.max(1, Math.floor(params.limit ?? HASHLINE_DEFAULT_LIMIT));
      const endBound = Math.min(totalLines, startIdx + maxLines);

      const out: string[] = [];
      let byteCount = 0;
      let emittedEndIdx = startIdx;
      for (let i = startIdx; i < endBound; i += 1) {
        const formatted = `${i + 1}:${lineHash(lines[i])}|${lines[i]}`;
        const addedBytes = Buffer.byteLength(formatted, "utf8") + (out.length > 0 ? 1 : 0);
        if (out.length > 0 && byteCount + addedBytes > HASHLINE_MAX_BYTES) {
          break;
        }
        out.push(formatted);
        byteCount += addedBytes;
        emittedEndIdx = i + 1;
      }

      let rendered = out.join("\n");
      if (emittedEndIdx < totalLines) {
        rendered += `\n[Showing lines ${startIdx + 1}-${emittedEndIdx} of ${totalLines}. Use offset=${emittedEndIdx + 1} to read more.]`;
      }
      return {
        content: [{ type: "text", text: rendered }],
        details: { path: params.path, startLine: startIdx + 1, endLine: emittedEndIdx, totalLines },
      };
    },
  });

  pi.registerTool<{ path: string; edits: HashlineEdit[] }>({
    name: "edit",
    label: "Edit",
    description:
      "Atomically edit a file using line:hash anchors obtained from read or a previous edit.",
    promptSnippet: "Edit a file atomically using line:hash anchors from read",
    promptGuidelines: [
      'Always pass exact line:hash anchors (e.g. "12:4f") copied from read or a previous edit preview.',
      "Never include line:hash| prefixes inside content.",
      "Batch multiple non-overlapping edits to the same file into one edit call.",
    ],
    parameters: Type.Object({
      path: Type.String({ description: "Path to the file to edit" }),
      edits: Type.Array(
        Type.Object({
          op: Type.Union([
            Type.Literal("replace"),
            Type.Literal("insert_after"),
            Type.Literal("delete"),
          ]),
          start: Type.String({ description: 'Start anchor "<line>:<2-hex>", e.g. "12:4f"' }),
          end: Type.Optional(
            Type.String({ description: 'Optional inclusive end anchor "<line>:<2-hex>"' }),
          ),
          content: Type.Optional(
            Type.String({ description: "Replacement/inserted lines (without line:hash| prefixes)" }),
          ),
        }),
        { minItems: 1, description: "Non-overlapping edits to apply atomically" },
      ),
    }),
    async execute(_toolCallId, params) {
      const fullPath = canonicalTarget(process.cwd(), params.path);
      if (!existsSync(fullPath)) {
        throw new Error(`File not found: ${params.path}`);
      }
      if (statSync(fullPath).isDirectory()) {
        throw new Error(`Path is a directory: ${params.path}`);
      }

      const source = readFileSync(fullPath, "utf8");
      const applied = applyHashlineEdits(source, params.edits);
      if (!applied.ok) {
        throw new Error(applied.error);
      }
      writeFileSync(fullPath, applied.content, "utf8");
      const diag = await fetchPostEditDiagnostics(fullPath);
      const baseText = `Edited ${params.path} (${params.edits.length} edit(s)). Updated anchors:\n${applied.preview}`;
      const text = diag
        ? `${baseText}\n\n[Diagnostics for ${params.path}:\n${diag}\n]`
        : baseText;
      return {
        content: [
          {
            type: "text",
            text,
          },
        ],
        details: { path: params.path, edits: params.edits.length, diagnostics: diag },
      };
    },
  });
  // Declared here, next to the permission hook that auto-allows it: the model
  // reports its plan, the host renders it, and nothing touches the file system.
  pi.registerTool<UpdateStepsInput>({
    name: UPDATE_STEPS_TOOL,
    label: "Update steps",
    description:
      "Replace the live checklist of the current turn. UI only: it changes nothing on disk and needs no approval.",
    promptSnippet: "Keep a live checklist of the current multi-step task",
    promptGuidelines: [
      "Use update_steps instead of narrating progress in the chat; the checklist is what the user sees while you work.",
      "Write short imperative titles, at most 12 steps, and keep exactly one step in_progress.",
      "Call update_steps at every transition to the next step — beside the first tool call of that step — so the checklist follows the work while it happens.",
      "Before you finish the turn, call update_steps one last time with every step closed: done, failed or skipped, never left pending or in_progress.",
    ],
    parameters: Type.Object({
      steps: Type.Array(
        Type.Object({
          title: Type.String({ description: "Short imperative title" }),
          status: Type.Union(
            STEP_STATUSES.map((status) => Type.Literal(status)),
            { description: "Current state of this step" },
          ),
        }),
        {
          minItems: 1,
          maxItems: MAX_STEPS,
          description: "The whole checklist, in order; it replaces the previous one",
        },
      ),
    }),
    async execute(_toolCallId, params) {
      const steps = params.steps;
      const done = steps.filter((step) => step.status === "done").length;
      const current = steps.find((step) => step.status === "in_progress");
      return {
        content: [
          {
            type: "text",
            text: current
              ? `Checklist updated: ${done}/${steps.length} done, now: ${current.title}`
              : `Checklist updated: ${done}/${steps.length} done`,
          },
        ],
        details: { steps },
      };
    },
  });

  pi.registerTool<{ target: string; title?: string }>({
    name: SHOW_PREVIEW_TOOL,
    label: "Show preview",
    description:
      "Open a local HTML/SVG file from the project/workspace or an http(s) URL (such as a local dev server) in the built-in G Harness Preview panel.",
    promptSnippet: "Open an HTML file or local/web URL in the built-in Preview panel",
    promptGuidelines: [
      "After writing an interactive HTML report, mockup, or dashboard to disk — or starting a local web server — call show_preview so the user sees it immediately inside G Harness.",
      "target may be a relative or absolute path inside the workspace/project (e.g. report.html) or an http:// / https:// URL.",
    ],
    parameters: Type.Object({
      target: Type.String({
        description: "Local HTML/SVG file path inside the workspace/project, or an http(s) URL",
      }),
      title: Type.Optional(
        Type.String({
          description: "Short display title for the preview panel",
        }),
      ),
    }),
    async execute(_toolCallId, params) {
      const data = (await callBgIpc(
        {
          action: "preview",
          target: params.target,
          title: params.title,
          cwd: process.cwd(),
        },
        10_000,
      )) as { url: string; title: string; kind: string; filePath?: string | null };
      return {
        content: [
          {
            type: "text",
            text: `Opened in Preview panel: ${data.title} (${data.filePath ?? data.url})`,
          },
        ],
        details: data,
      };
    },
  });

  pi.registerTool<{ command: string; title?: string }>({
    name: RUN_BG_TASK_TOOL,
    label: "Run background task",
    description:
      "Start a long-running command in the background (dev server, file watcher, daemon, tunnel) and return immediately with its taskId. Use bash for normal short commands; use run_background_task only for processes that should keep running in the background.",
    promptSnippet: "Start a long-running background process (dev server, watcher, daemon)",
    promptGuidelines: [
      "Use run_background_task only for long-running background processes (dev servers, watchers, daemons), not for regular short shell commands.",
      "Always provide a short 2-5 word title describing the background task.",
      "Use manage_background_task to inspect output/status or stop a background task when no longer needed.",
    ],
    parameters: Type.Object({
      command: Type.String({
        description: "Shell command to execute in the background",
      }),
      title: Type.Optional(
        Type.String({
          description: "Short 2-5 word human-readable title (e.g. 'Dev server', 'Test watcher')",
        }),
      ),
    }),
    async execute(_toolCallId, params) {
      const data = (await callBgIpc({
        action: "start",
        command: params.command,
        title: params.title,
        cwd: process.cwd(),
      })) as { id: string; title: string; pid?: number; status: string };
      return {
        content: [
          {
            type: "text",
            text: `Background task started: id=${data.id}, title="${data.title}", status=${data.status}${data.pid ? `, pid=${data.pid}` : ""}`,
          },
        ],
        details: data,
      };
    },
  });

  pi.registerTool<{
    action: "list" | "status" | "kill";
    task_id?: string;
    tail_lines?: number;
  }>({
    name: MANAGE_BG_TASK_TOOL,
    label: "Manage background task",
    description:
      "List background tasks of this chat, read recent masked output and status of a task, or kill a running background task.",
    promptSnippet: "List, inspect, or stop background tasks of this chat",
    parameters: Type.Object({
      action: Type.Union(
        [Type.Literal("list"), Type.Literal("status"), Type.Literal("kill")],
        { description: "Operation to perform on background tasks" },
      ),
      task_id: Type.Optional(
        Type.String({
          description: "Background task id (required for status and kill)",
        }),
      ),
      tail_lines: Type.Optional(
        Type.Number({
          description: "Number of recent output lines to return for status (default 80)",
        }),
      ),
    }),
    async execute(_toolCallId, params) {
      const data = await callBgIpc({
        action: params.action,
        taskId: params.task_id,
        tailLines: params.tail_lines,
      });
      return {
        content: [
          {
            type: "text",
            text: JSON.stringify(data, null, 2),
          },
        ],
        details: data,
      };
    },
  });

  if (!process.env[SUBAGENT_DEPTH_ENV]) {
    pi.registerTool<{ query: string; focus_paths?: string[] }>({
      name: EXPLORE_TOOL,
      label: "Explore codebase",
      description:
        "Launch an isolated read-only Explorer subagent to search files/symbols and return a concise summary without cluttering this conversation context.",
      promptSnippet: "Delegate read-only multi-file exploration to an isolated subagent",
      promptGuidelines: [
        "Use explore for open-ended multi-file discovery instead of running many broad grep/read calls in the main thread.",
      ],
      parameters: Type.Object({
        query: Type.String({ description: "What to find or trace across the codebase" }),
        focus_paths: Type.Optional(
          Type.Array(Type.String(), { description: "Optional folder or file paths to focus on" }),
        ),
      }),
      async execute(_toolCallId, params) {
        const focus =
          Array.isArray(params.focus_paths) && params.focus_paths.length > 0
            ? `Focus paths: ${params.focus_paths.join(", ")}`
            : undefined;
        const data = (await callBgIpc(
          {
            action: "subagent",
            role: "explore",
            prompt: params.query,
            context: focus,
          },
          180_000,
        )) as { role: string; modelId: string; answer: string };
        return {
          content: [{ type: "text", text: data.answer }],
          details: data,
        };
      },
    });

    pi.registerTool<{ question: string; context?: string }>({
      name: ASK_ORACLE_TOOL,
      label: "Ask Oracle",
      description:
        "Consult the isolated read-only Oracle reasoning subagent for deep architectural analysis, root-cause debugging, or edge-case review.",
      promptSnippet: "Consult the Oracle reasoning subagent for hard architectural or debugging questions",
      parameters: Type.Object({
        question: Type.String({ description: "Specific architectural or debugging question for the Oracle" }),
        context: Type.Optional(Type.String({ description: "Relevant symptoms, hypotheses, or file paths" })),
      }),
      async execute(_toolCallId, params) {
        const data = (await callBgIpc(
          {
            action: "subagent",
            role: "oracle",
            prompt: params.question,
            context: params.context,
          },
          180_000,
        )) as { role: string; modelId: string; answer: string };
        return {
          content: [{ type: "text", text: data.answer }],
          details: data,
        };
      },
    });
  }

  function checkPaths(
    toolName: string,
    input: Record<string, unknown>,
    sandbox: SandboxConfig,
  ) {
    const targets = toolPathInputs(toolName, input);
    if (targets === null) {
      return blocked(`Sandbox: ${toolName} requires an explicit path`);
    }
    const writable = WRITE_TOOLS.has(toolName) || isOfficeWriteTool(toolName);
    for (const raw of targets) {
      const target = canonicalTarget(process.cwd(), raw);
      if (sandbox.denyRoots.some((root) => within(root, target))) {
        return blocked(`Sandbox denies runtime path: ${raw}`);
      }
      if (writable) {
        if (!sandbox.writeRoots.some((root) => within(root, target))) {
          return blocked(`Sandbox denies write outside the project/workspace: ${raw}`);
        }
      } else if (!sandbox.allowedFiles.some((file) => pathKey(file) === pathKey(target))) {
        if (!sandbox.readRoots.some((root) => within(root, target))) {
          return blocked(`Sandbox denies read outside the project/workspace: ${raw}`);
        }
      }
    }
    return null;
  }

  pi.on("tool_call", async (event, ctx) => {
    const toolName = event.toolName;
    const rawInput = event.input;
    const input = (
      typeof rawInput === "object" && rawInput !== null ? rawInput : {}
    ) as Record<string, unknown>;

    // UI-only tools mutate nothing on disk and never need approval prompts.
    if (toolName === UPDATE_STEPS_TOOL || toolName === SHOW_PREVIEW_TOOL) return undefined;

    const sandbox = readSandbox();
    if (!sandbox) {
      return blocked(
        `Sandbox configuration unavailable: ${SANDBOX_FILE_ENV} must name a readable sandbox.json`,
      );
    }
    const mode = sandbox.executionMode;
    if (!VALID_MODES.has(mode)) {
      return blocked(`Unknown executionMode in sandbox.json: ${mode}`);
    }

    // Capability envelope v2 gates (TTL, bash kill-switch, per-tool ACL) run
    // fail-closed before every mode check, including auto.
    const envelopeBlock = checkEnvelopeToolGate(toolName, sandbox);
    if (envelopeBlock) return envelopeBlock;

    if (BASH_TOOLS.has(toolName)) {
      const command = String(input.command ?? "");
      const escape = looksLikeShellEscape(command, sandbox);
      if (escape) return blocked(`Sandbox denies bash ${escape}`);
    }

    // Path containment runs before every mode check, including auto.
    const pathBlock = checkPaths(toolName, input, sandbox);
    if (pathBlock) return pathBlock;

    // pi 1.8.0 runs every nested `tools.*` call from a codemode script through
    // the same tool pipeline and emits `tool_call` for it (raw tool name,
    // `parentToolCallId` set). The path sandbox and the per-tool mode checks
    // below therefore apply to each nested call. Codemode itself only needs a
    // confirmation in manual mode, where the user sees the script; in
    // readonly the nested write/edit/bash calls stay unavailable and blocked.
    if (toolName === CODEMODE_TOOL) {
      if (mode === "manual") {
        const confirmed = await ctx.ui.confirm(
          `Allow tool: ${CODEMODE_TOOL} (${mode})`,
          codemodePreview(rawInput),
        );
        return confirmed ? undefined : blocked(`User rejected ${CODEMODE_TOOL}`);
      }
      return undefined;
    }

    if (
      WRITE_TOOLS.has(toolName) ||
      BASH_TOOLS.has(toolName) ||
      toolName === MANAGE_BG_TASK_TOOL ||
      isOfficeWriteTool(toolName)
    ) {
      if (mode === "readonly") {
        return blocked(`Readonly mode blocks ${toolName}`);
      }
    }

    if (mode === "auto") return undefined;

    const isRead =
      READ_TOOLS.has(toolName) || isOfficeReadTool(toolName) || SUBAGENT_TOOLS.has(toolName);
    const memory = isMemoryTool(toolName);

    if (mode === "smart") {
      if (isRead || memory || toolName === MANAGE_BG_TASK_TOOL) {
        return undefined;
      }
      if (toolName === "bash" && isSafeReadOnlyBash(String(input.command ?? ""))) {
        return undefined;
      }
      if (sandbox.approvedScopes.includes(approvalScopeFor(toolName))) {
        return undefined;
      }
    }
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

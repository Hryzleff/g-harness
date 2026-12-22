import { formatPlural, getLocale, t, type Locale } from "./i18n";
import { chatPlurals } from "./i18n/messages/chat";
import { toolSummary } from "./tool-summary";
import type { ChatMessage, PlanStep, TimelineSegment, ToolCall } from "./types";

/** Built-in read tools summarized under one group label (e.g. "4 reads"). */
const READ_TOOLS = new Set(["read", "grep", "find", "ls"]);
const READ_GROUP_KEY = "__read__";

/** Tools whose output belongs in the task drawer: they run something. */
const TASK_TOOLS = new Set(["bash", "codemode"]);

export type ActivityItem =
  | { kind: "tool"; call: ToolCall }
  | { kind: "note"; text: string }
  | { kind: "thought"; text: string; durationMs?: number };

/**
 * Interleaves the segments of a turn with its tool calls.
 *
 * `afterTools` is the number of calls that had already started when the segment
 * closed, so the chronology is rebuilt by position instead of by timestamp —
 * several events of one turn share the same second. A `thought` keeps its own
 * `thought` kind: one thinking block is one row, never a merged wall of text.
 */
export function activityItems(
  timeline: TimelineSegment[],
  toolCalls: ToolCall[],
): ActivityItem[] {
  const segments = timeline
    .map((segment, index) => ({ segment, index }))
    .filter((item) => item.segment.text.trim().length > 0)
    .sort(
      (left, right) => left.segment.afterTools - right.segment.afterTools || left.index - right.index,
    );
  const items: ActivityItem[] = [];
  let cursor = 0;
  let emittedTools = 0;
  const emit = (segment: TimelineSegment) => {
    items.push(
      segment.kind === "thought"
        ? { kind: "thought", text: segment.text, durationMs: segment.durationMs }
        : { kind: "note", text: segment.text },
    );
  };
  for (const call of toolCalls) {
    while (cursor < segments.length && segments[cursor].segment.afterTools <= emittedTools) {
      emit(segments[cursor].segment);
      cursor += 1;
    }
    items.push({ kind: "tool", call });
    emittedTools += 1;
  }
  while (cursor < segments.length) {
    emit(segments[cursor].segment);
    cursor += 1;
  }
  return items;
}

export function itemsOf(message: ChatMessage): ActivityItem[] {
  return activityItems(message.timeline, message.toolCalls);
}

export function formatDuration(ms: number, locale: Locale = getLocale()): string {
  if (!Number.isFinite(ms) || ms <= 0) return "";
  if (ms < 1000) return t("activity.duration.ms", { value: Math.round(ms) }, locale);
  if (ms < 60_000) return t("activity.duration.s", { value: (ms / 1000).toFixed(1) }, locale);
  const minutes = Math.floor(ms / 60_000);
  const seconds = Math.round((ms % 60_000) / 1000);
  return t("activity.duration.minSec", { minutes, seconds }, locale);
}

function toolGroupKey(call: ToolCall): string {
  const name = call.toolName.trim();
  return READ_TOOLS.has(name.toLowerCase()) ? READ_GROUP_KEY : name;
}

function formatGroupLabel(key: string, count: number, locale: Locale): string {
  if (key === READ_GROUP_KEY) {
    return formatPlural(count, chatPlurals.read, locale);
  }
  return key;
}

export type ActivitySummary = {
  /** Tool calls in the turn. */
  actions: number;
  /** Tool calls plus intermediate notes: what the expanded list shows. */
  steps: number;
  errors: number;
  running: boolean;
  durationMs: number;
  /** Top tool labels with their counts, largest first. */
  groups: Array<{ label: string; count: number }>;
  /** e.g. `24 actions · 18 bash, 4 reads · 1 error · 42.0s` */
  label: string;
};

export function summarizeActivity(
  message: ChatMessage,
  locale: Locale = getLocale(),
): ActivitySummary | null {
  const items = itemsOf(message);
  const calls = items.flatMap((item) => (item.kind === "tool" ? [item.call] : []));
  // A thought is context, not a step: it must not inflate "step N" or the label.
  const steps = items.filter((item) => item.kind !== "thought").length;
  if (calls.length === 0 && steps === 0) return null;

  const counts = new Map<string, number>();
  for (const call of calls) {
    const key = toolGroupKey(call);
    counts.set(key, (counts.get(key) ?? 0) + 1);
  }
  const groups = [...counts.entries()]
    .map(([key, count]) => ({ label: formatGroupLabel(key, count, locale), count }))
    .sort((left, right) => right.count - left.count || left.label.localeCompare(right.label))
    .slice(0, 3);

  const errors = calls.filter((call) => call.status === "error").length;
  const running = calls.some((call) => call.status === "running");
  const durationMs = calls.reduce((sum, call) => sum + (call.durationMs ?? 0), 0);
  const duration = formatDuration(durationMs, locale);

  const actionWord = formatPlural(calls.length, chatPlurals.action, locale);
  const parts = [`${calls.length} ${actionWord}`];
  if (groups.length > 0) {
    parts.push(groups.map((group) => `${group.count} ${group.label}`).join(", "));
  }
  if (errors > 0) {
    const errorWord = formatPlural(errors, chatPlurals.error, locale);
    parts.push(`${errors} ${errorWord}`);
  }
  if (duration) parts.push(duration);

  return {
    actions: calls.length,
    steps,
    errors,
    running,
    durationMs,
    groups,
    label: parts.join(" · "),
  };
}

/** `bash: cargo test --lib` for the collapsed live row while a tool call is running. */
export function currentActionLabel(message: ChatMessage): string | null {
  const calls = message.toolCalls ?? [];
  const running = [...calls].reverse().find((call) => call.status === "running");
  if (!running) return null;
  const summary = toolSummary(running);
  return summary ? `${running.toolName}: ${summary}` : running.toolName;
}

/** Label shown next to the spinner in a live ActivityBlock header. */
export function liveActivityLabel(
  message: ChatMessage,
  locale: Locale = getLocale(),
  turnStatus?: string,
): string {
  if (turnStatus?.trim()) return turnStatus.trim();
  const running = currentActionLabel(message);
  if (running) return running;
  if ((message.thinking ?? "").trim().length > 0) {
    return t("activity.thinking", undefined, locale);
  }
  return t("activity.preparing", undefined, locale);
}

/** Progress of a checklist: done over total, for the collapsed card. */
export function stepsProgress(steps: PlanStep[]): { done: number; total: number } {
  return {
    done: steps.filter((step) => step.status === "done").length,
    total: steps.length,
  };
}

/** Whether a call opens the task output drawer instead of expanding inline. */
export function isTaskTool(call: ToolCall): boolean {
  return TASK_TOOLS.has(call.toolName.trim()) || call.serverId !== "pi";
}

/** Human-readable server label for a tool call, localizing built-in tools. */
export function toolServerLabel(call: ToolCall, locale: Locale = getLocale()): string {
  if (
    call.serverId === "pi" ||
    call.serverName === "pi · built-in tool" ||
    call.serverName === "Built-in"
  ) {
    return t("tool.builtin", undefined, locale);
  }
  return call.serverName;
}

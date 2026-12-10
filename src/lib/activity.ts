import type { ChatMessage, PlanStep, TimelineSegment, ToolCall } from "./types";
import { toolSummary } from "./tool-summary";
import { plural } from "./utils";

/** Built-in read tools that one label can summarize: "4 чтения". */
const READ_TOOLS = new Set(["read", "grep", "find", "ls"]);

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
    .sort((left, right) => left.segment.afterTools - right.segment.afterTools || left.index - right.index);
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

export function formatDuration(ms: number): string {
  if (!Number.isFinite(ms) || ms <= 0) return "";
  if (ms < 1000) return `${Math.round(ms)} мс`;
  if (ms < 60_000) return `${(ms / 1000).toFixed(1)} с`;
  const minutes = Math.floor(ms / 60_000);
  const seconds = Math.round((ms % 60_000) / 1000);
  return `${minutes} мин ${seconds} с`;
}

function toolLabel(call: ToolCall): string {
  const name = call.toolName.trim();
  return READ_TOOLS.has(name.toLowerCase()) ? "чтения" : name;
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
  /** `24 действия · 18 bash, 4 чтения · 1 ошибка · 42 с` */
  label: string;
};

export function summarizeActivity(message: ChatMessage): ActivitySummary | null {
  const items = itemsOf(message);
  const calls = items.flatMap((item) => (item.kind === "tool" ? [item.call] : []));
  // A thought is context, not a step: it must not inflate "шаг N" or the label.
  const steps = items.filter((item) => item.kind !== "thought").length;
  if (calls.length === 0 && steps === 0) return null;

  const counts = new Map<string, number>();
  for (const call of calls) {
    const label = toolLabel(call);
    counts.set(label, (counts.get(label) ?? 0) + 1);
  }
  const groups = [...counts.entries()]
    .map(([label, count]) => ({ label, count }))
    .sort((left, right) => right.count - left.count || left.label.localeCompare(right.label))
    .slice(0, 3);

  const errors = calls.filter((call) => call.status === "error").length;
  const running = calls.some((call) => call.status === "running");
  const durationMs = calls.reduce((sum, call) => sum + (call.durationMs ?? 0), 0);
  const duration = formatDuration(durationMs);

  const parts = [`${calls.length} ${plural(calls.length, ["действие", "действия", "действий"])}`];
  if (groups.length > 0) {
    parts.push(groups.map((group) => `${group.count} ${group.label}`).join(", "));
  }
  if (errors > 0) {
    parts.push(`${errors} ${plural(errors, ["ошибка", "ошибки", "ошибок"])}`);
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

/** `bash: cargo test --lib` for the collapsed live row. */
export function currentActionLabel(message: ChatMessage): string | null {
  const calls = message.toolCalls ?? [];
  const last = [...calls].reverse().find((call) => call.status === "running") ?? calls.at(-1);
  if (!last) return null;
  const summary = toolSummary(last);
  return summary ? `${last.toolName}: ${summary}` : last.toolName;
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

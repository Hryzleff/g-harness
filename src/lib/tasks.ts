import { commandOf, firstLine, toolSummary } from "./tool-summary";
import type { BackgroundTask, ToolCall } from "./types";

export type SessionTaskStatus = "running" | "done" | "error";

/**
 * One command of the current chat, as the task pill and the output drawer see
 * it: the live chunks of `tool_execution_update` and the final result are the
 * same entry, so a call never appears twice.
 */
export type SessionTask = {
  /** The tool call id: one call is one task. */
  id: string;
  /** One line for the pill and the drawer list. */
  title: string;
  /** The full payload, for the drawer header and the copy button. */
  command: string;
  toolName: string;
  status: SessionTaskStatus;
  output: string;
  /** Epoch milliseconds; the drawer needs it for the running duration. */
  startedAt: number;
  durationMs?: number;
  /** True for real background processes owned by the Rust host. */
  isBackground?: boolean;
  exitCode?: number | null;
  pid?: number | null;
};

export function sessionTaskFromBackground(bg: BackgroundTask): SessionTask {
  return {
    id: bg.id,
    title: bg.title,
    command: bg.command,
    toolName: "background",
    status: bg.status,
    output: bg.output,
    startedAt: bg.startedAt,
    durationMs: bg.durationMs ?? undefined,
    isBackground: true,
    exitCode: bg.exitCode ?? null,
    pid: bg.pid ?? null,
  };
}

/**
 * Live output is capped: a chatty build must not grow the store without a
 * bound. The newest bytes are the interesting ones, so the head is dropped.
 */
export const TASK_OUTPUT_LIMIT = 200_000;

function statusOf(call: ToolCall): SessionTaskStatus {
  if (call.status === "running") return "running";
  return call.status === "error" ? "error" : "done";
}

export function taskOf(call: ToolCall, startedAt = Date.now()): SessionTask {
  return {
    id: call.id,
    title: firstLine(toolSummary(call), 120) || call.toolName,
    command: commandOf(call) ?? toolSummary(call),
    toolName: call.toolName,
    status: statusOf(call),
    output: "",
    startedAt,
    durationMs: call.durationMs ?? undefined,
  };
}

export function appendTaskOutput(task: SessionTask, chunk: string): SessionTask {
  if (!chunk) return task;
  // pi reports the whole partial result on every update for some tools, so a
  // chunk that repeats what the log already ends with would double the text.
  if (task.output.endsWith(chunk)) return task;
  const next = task.output + chunk;
  return {
    ...task,
    output: next.length > TASK_OUTPUT_LIMIT ? next.slice(-TASK_OUTPUT_LIMIT) : next,
  };
}

export function settleTask(
  task: SessionTask,
  status: SessionTaskStatus,
  durationMs: number | undefined,
  resultText: string | null,
): SessionTask {
  return {
    ...task,
    status,
    durationMs: durationMs ?? task.durationMs,
    // The live stream wins when it has text: the settled result is truncated
    // to head and tail by the backend, the stream is what the user watched.
    output: task.output || (resultText ?? ""),
  };
}

export function resultTextOf(call: ToolCall): string | null {
  const result = call.result;
  if (!result) return null;
  if (typeof result.text === "string" && result.text.length > 0) return result.text;
  return null;
}

/** Whether a task is still running, for the pill's spinner and wording. */
export function runningCount(tasks: SessionTask[]): number {
  return tasks.filter((task) => task.status === "running").length;
}

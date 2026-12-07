import type { PiEvent } from "./types";

export type SessionStatus = "idle" | "streaming" | "waiting-approval" | "error";

/** A `tool_approval_request` without the discriminant: what the UI has to answer. */
export type Approval = Omit<
  Extract<PiEvent, { type: "tool_approval_request" }>,
  "type"
>;

export interface SessionRun {
  status: SessionStatus;
  streamingMessageId: string | null;
  text: string;
  thinking: string;
  approvals: Approval[];
  lastError?: string;
}

export type Runs = Record<string, SessionRun>;

export function emptyRun(): SessionRun {
  return {
    status: "idle",
    streamingMessageId: null,
    text: "",
    thinking: "",
    approvals: [],
  };
}

/**
 * Apply one event to exactly one session. Pure: the input map is never mutated and
 * an unknown session starts from `emptyRun()` instead of throwing.
 */
export function applyPiEvent(runs: Runs, sessionId: string, event: PiEvent): Runs {
  const current = runs[sessionId] ?? emptyRun();
  return { ...runs, [sessionId]: reduceRun(current, event) };
}

export function statusOf(runs: Runs, sessionId: string): SessionStatus {
  return runs[sessionId]?.status ?? "idle";
}

export function approvalFor(
  runs: Runs,
  sessionId: string,
  approvalId: string,
): Approval | undefined {
  return runs[sessionId]?.approvals.find((approval) => approval.approvalId === approvalId);
}

function reduceRun(run: SessionRun, event: PiEvent): SessionRun {
  switch (event.type) {
    case "text_delta":
      return { ...working(run), text: run.text + event.delta };
    case "thinking_delta":
      return { ...working(run), thinking: run.thinking + event.delta };
    case "tool_call_start":
    case "tool_call_result":
      // Tool activity carries no transcript text of its own, it only proves the
      // session is busy. A pending approval keeps priority over "streaming".
      return working(run);
    case "tool_approval_request": {
      const approval: Approval = {
        approvalId: event.approvalId,
        title: event.title,
        message: event.message,
      };
      const rest = run.approvals.filter((item) => item.approvalId !== approval.approvalId);
      return { ...run, status: "waiting-approval", approvals: [...rest, approval] };
    }
    case "usage_updated":
      // Context accounting lives in the store; the run itself does not change.
      return run;
    case "context_restarted":
      return run;
    case "error":
      // Keep the text streamed so far: the error is an annotation, not a wipe.
      return { ...run, status: "error", lastError: event.message };
    case "done":
      // pi closes a failed turn with `done` right after `error`; the failure
      // marker has to outlive that event or the sidebar would never show it.
      return {
        ...run,
        status: run.status === "error" ? "error" : "idle",
        streamingMessageId: null,
        approvals: [],
      };
  }
}

function working(run: SessionRun): SessionRun {
  if (run.status === "waiting-approval") return run;
  return { ...run, status: "streaming" };
}

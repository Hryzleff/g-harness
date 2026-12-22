import type { PiEvent } from "./types";

export type SessionStatus = "idle" | "streaming" | "waiting-approval" | "error";

/** A `tool_approval_request` without the discriminant: what the UI has to answer. */
export type Approval = Omit<
  Extract<PiEvent, { type: "tool_approval_request" }>,
  "type"
>;

export interface SessionRun {
  status: SessionStatus;
  /**
   * A turn is in flight. Independent of `status`: an `error` annotates a live
   * turn, so only `done` (or an explicit cancel) ends it.
   */
  active: boolean;
  streamingMessageId: string | null;
  text: string;
  thinking: string;
  approvals: Approval[];
  lastError?: string;
  /** Transient runtime status inside an active turn (retry backoff / compaction). */
  turnStatus?: string;
}

export type Runs = Record<string, SessionRun>;

export function emptyRun(): SessionRun {
  return {
    status: "idle",
    active: false,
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

/**
 * Liveness, not display status: a mid-turn `error` keeps the turn busy, and a
 * pending approval blocks the chat even before the first delta arrives. Scoped
 * to one session, so a background turn never freezes another chat's composer.
 *
 * The UI selects this through a scalar value (`isSessionBusy(id)`), never by
 * subscribing to the function itself: a stable function reference never changes,
 * so zustand would never re-render on a run-state transition.
 */
export function runBusy(run: SessionRun | undefined): boolean {
  return run !== undefined && (run.active || run.approvals.length > 0);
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
      return { ...recovered(run), text: run.text + event.delta };
    case "thinking_delta":
      return { ...recovered(run), thinking: run.thinking + event.delta };
    case "tool_call_start":
    case "tool_call_result":
      // Tool activity carries no transcript text of its own, it only proves the
      // session is busy. A pending approval keeps priority over "streaming".
      return working(run);
    case "tool_execution_update":
      // Tool progress is not rendered yet: it must not repaint or end a run.
      return run;
    case "segment_closed":
      // The streamed buffer of one assistant message ends here: an intermediate
      // step leaves the live text (it now lives in the chronology), the final
      // one replaces it with the authoritative, masked answer, and a closed
      // thought only empties the live thinking buffer of this step.
      if (event.kind === "thought") return { ...recovered(run), thinking: "" };
      return event.kind === "final"
        ? { ...recovered(run), text: event.text }
        : { ...recovered(run), text: "" };
    case "steps_updated":
      return working(run);
    case "tool_approval_request": {
      const approval: Approval = {
        approvalId: event.approvalId,
        title: event.title,
        message: event.message,
        ...(event.scope ? { scope: event.scope } : {}),
      };
      const rest = run.approvals.filter((item) => item.approvalId !== approval.approvalId);
      return {
        ...run,
        active: true,
        status: "waiting-approval",
        approvals: [...rest, approval],
      };
    }
    case "turn_status":
      return {
        ...run,
        turnStatus: event.status ?? undefined,
      };
    case "usage_updated":
      // Context accounting lives in the store; the run itself does not change.
      return run;
    case "context_restarted":
      return run;
    case "error":
      // Annotation, not an ending: the turn stays live, later deltas still land
      // and the streamed text so far is kept. A pending approval keeps the run
      // answerable instead of hiding behind the failure status.
      return {
        ...run,
        status: run.approvals.length > 0 ? "waiting-approval" : "error",
        lastError: event.message,
      };
    case "done":
      // pi closes a failed turn with `done` right after `error`; the failure
      // marker has to outlive that event or the sidebar would never show it.
      // `lastError` (not the transient status) is what marks the turn failed,
      // because a recovered stream may have set the status back to streaming.
      return {
        ...run,
        active: false,
        status: run.lastError ? "error" : "idle",
        streamingMessageId: null,
        approvals: [],
        turnStatus: undefined,
      };
  }
}

function working(run: SessionRun): SessionRun {
  const live = { ...run, active: true };
  return run.status === "waiting-approval" ? live : { ...live, status: "streaming" };
}

/**
 * A delta after an `error` proves the stream is alive again: the failure badge
 * is stale and must not survive until the next `send`. A turn that never
 * recovers keeps `lastError`, because `done` reads it as the failure marker.
 */
function recovered(run: SessionRun): SessionRun {
  const live = working(run);
  if (live.lastError === undefined && live.turnStatus === undefined) return live;
  return { ...live, lastError: undefined, turnStatus: undefined };
}

import { describe, expect, it } from "vitest";
import { applyPiEvent, approvalFor, emptyRun, runBusy, statusOf } from "./session-runs";

const runs = { a: emptyRun(), b: emptyRun() };

describe("applyPiEvent", () => {
  it("keeps streaming state per session", () => {
    const afterA = applyPiEvent(runs, "a", { type: "text_delta", delta: "hello" });
    expect(afterA.a.text).toBe("hello");
    expect(afterA.b.text).toBe("");
    expect(afterA.a.status).toBe("streaming");
    expect(afterA.b.status).toBe("idle");
  });

  it("done for one session leaves the other streaming", () => {
    const streaming = applyPiEvent(runs, "a", { type: "text_delta", delta: "x" });
    const both = applyPiEvent(streaming, "b", { type: "text_delta", delta: "y" });
    const doneA = applyPiEvent(both, "a", { type: "done", messageId: "m1", stopped: false });
    expect(doneA.a.status).toBe("idle");
    expect(doneA.b.status).toBe("streaming");
    expect(doneA.b.text).toBe("y");
  });

  it("keeps both approvals independent", () => {
    const withA = applyPiEvent(runs, "a", {
      type: "tool_approval_request",
      approvalId: "ap-a",
      title: "t",
      message: "m",
    });
    const withBoth = applyPiEvent(withA, "b", {
      type: "tool_approval_request",
      approvalId: "ap-b",
      title: "t",
      message: "m",
    });
    expect(withBoth.a.approvals.map((a) => a.approvalId)).toEqual(["ap-a"]);
    expect(withBoth.b.approvals.map((a) => a.approvalId)).toEqual(["ap-b"]);
    expect(withBoth.a.status).toBe("waiting-approval");
  });

  it("creates an empty run for an unknown session", () => {
    const after = applyPiEvent(runs, "c", { type: "text_delta", delta: "hi" });
    expect(after.c.text).toBe("hi");
    expect(after.c.thinking).toBe("");
    expect(after.c.approvals).toEqual([]);
    expect(after.a.text).toBe("");
  });

  it("does not mutate the runs it was given", () => {
    const before = applyPiEvent(runs, "a", { type: "text_delta", delta: "hello" });
    applyPiEvent(before, "a", { type: "text_delta", delta: " world" });
    expect(before.a.text).toBe("hello");
    expect(runs.a.text).toBe("");
  });

  it("keeps the accumulated text when an error arrives", () => {
    const streaming = applyPiEvent(runs, "a", { type: "text_delta", delta: "part" });
    const failed = applyPiEvent(streaming, "a", { type: "error", message: "boom" });
    expect(failed.a.status).toBe("error");
    expect(failed.a.lastError).toBe("boom");
    expect(failed.a.text).toBe("part");
    expect(failed.b.status).toBe("idle");
  });

  it("done clears approvals and the streaming message id", () => {
    const pending = applyPiEvent(runs, "a", {
      type: "tool_approval_request",
      approvalId: "ap-a",
      title: "t",
      message: "m",
    });
    const withMessage = { ...pending, a: { ...pending.a, streamingMessageId: "m1" } };
    const done = applyPiEvent(withMessage, "a", {
      type: "done",
      messageId: "m1",
      stopped: false,
    });
    expect(done.a.approvals).toEqual([]);
    expect(done.a.streamingMessageId).toBeNull();
    expect(done.a.status).toBe("idle");
  });

  it("keeps a pending approval while the tool call is still running", () => {
    const pending = applyPiEvent(runs, "a", {
      type: "tool_approval_request",
      approvalId: "ap-a",
      title: "t",
      message: "m",
    });
    const delta = applyPiEvent(pending, "a", { type: "text_delta", delta: "x" });
    expect(delta.a.status).toBe("waiting-approval");
    expect(delta.a.approvals.map((a) => a.approvalId)).toEqual(["ap-a"]);
  });
});

describe("statusOf", () => {
  it("defaults to idle for a session without a run", () => {
    expect(statusOf(runs, "missing")).toBe("idle");
    expect(statusOf(runs, "a")).toBe("idle");
  });

  it("reports the status of the given session only", () => {
    const both = applyPiEvent(runs, "b", { type: "text_delta", delta: "y" });
    expect(statusOf(both, "b")).toBe("streaming");
    expect(statusOf(both, "a")).toBe("idle");
  });
});

describe("session status priority", () => {
  it("distinguishes streaming, waiting for approval and error", () => {
    const streaming = applyPiEvent(runs, "a", { type: "text_delta", delta: "x" });
    const waiting = applyPiEvent(streaming, "a", {
      type: "tool_approval_request",
      approvalId: "ap-a",
      title: "t",
      message: "m",
    });
    const failed = applyPiEvent(runs, "a", { type: "error", message: "boom" });

    expect(statusOf(streaming, "a")).toBe("streaming");
    expect(statusOf(waiting, "a")).toBe("waiting-approval");
    expect(statusOf(failed, "a")).toBe("error");
  });

  it("keeps the failed state after the closing done", () => {
    const failed = applyPiEvent(runs, "a", { type: "error", message: "boom" });
    // pi emits `error` and then `done` for a failed turn: the marker must survive
    // the closing event, otherwise the sidebar never shows the failure.
    const done = applyPiEvent(failed, "a", { type: "done", messageId: "m1", stopped: false });

    expect(statusOf(done, "a")).toBe("error");
    expect(done.a.lastError).toBe("boom");
    expect(statusOf(done, "b")).toBe("idle");
  });

  it("a_failed_turn_keeps_the_error_badge", () => {
    const failed = applyPiEvent(runs, "a", { type: "error", message: "boom" });
    // A turn that ends in failure has no later delta to prove the stream
    // recovered, so the closing `done` must keep the marker.
    const done = applyPiEvent(failed, "a", { type: "done", messageId: "m1", stopped: false });

    expect(done.a.lastError).toBe("boom");
    expect(statusOf(done, "a")).toBe("error");
  });

  it("a_recovered_stream_clears_the_error_badge", () => {
    const failed = applyPiEvent(runs, "a", { type: "error", message: "boom" });
    // A delta after an error proves the stream is alive again; the sidebar must
    // stop showing the failure without waiting for the next send.
    const recovered = applyPiEvent(failed, "a", { type: "text_delta", delta: "again" });

    expect(recovered.a.lastError).toBeUndefined();
    expect(recovered.a.status).toBe("streaming");
    expect(recovered.a.text).toBe("again");

    const done = applyPiEvent(recovered, "a", {
      type: "done",
      messageId: "m1",
      stopped: false,
    });
    expect(done.a.lastError).toBeUndefined();
    expect(statusOf(done, "a")).toBe("idle");
  });

  it("clears the error badge when thinking recovers the stream", () => {
    const failed = applyPiEvent(runs, "a", { type: "error", message: "boom" });
    const recovered = applyPiEvent(failed, "a", { type: "thinking_delta", delta: "hm" });

    expect(recovered.a.lastError).toBeUndefined();
    expect(recovered.a.status).toBe("streaming");
  });

  it("shows one failure and one live stream at the same time", () => {
    const failedA = applyPiEvent(runs, "a", { type: "error", message: "boom" });
    const doneA = applyPiEvent(failedA, "a", {
      type: "done",
      messageId: "m-a",
      stopped: false,
    });
    const both = applyPiEvent(doneA, "b", { type: "text_delta", delta: "still here" });

    expect(statusOf(both, "a")).toBe("error");
    expect(statusOf(both, "b")).toBe("streaming");
  });
});

describe("turn liveness", () => {
  it("keeps a run active across an error and stops it only at done", () => {
    const streaming = applyPiEvent(runs, "a", { type: "text_delta", delta: "x" });
    expect(streaming.a.active).toBe(true);

    // An error annotates the turn; it must not clear liveness or the next send
    // would reset the run and drop the buffer mid-answer.
    const failed = applyPiEvent(streaming, "a", { type: "error", message: "boom" });
    expect(failed.a.active).toBe(true);
    expect(failed.a.status).toBe("error");

    const done = applyPiEvent(failed, "a", { type: "done", messageId: "m1", stopped: false });
    expect(done.a.active).toBe(false);
    expect(done.a.status).toBe("error");
  });

  it("is active while an approval is pending", () => {
    const pending = applyPiEvent(runs, "a", {
      type: "tool_approval_request",
      approvalId: "ap-a",
      title: "t",
      message: "m",
    });
    expect(pending.a.active).toBe(true);
    expect(pending.a.status).toBe("waiting-approval");
  });
});

describe("runBusy", () => {
  it("is false for a missing or settled run", () => {
    expect(runBusy(undefined)).toBe(false);
    expect(runBusy(emptyRun())).toBe(false);
  });

  it("keeps a mid-turn error busy so the composer stays locked", () => {
    const streaming = applyPiEvent(runs, "a", { type: "text_delta", delta: "x" });
    const failed = applyPiEvent(streaming, "a", { type: "error", message: "boom" });
    expect(failed.a.active).toBe(true);
    expect(runBusy(failed.a)).toBe(true);
    const done = applyPiEvent(failed, "a", { type: "done", messageId: "m1", stopped: false });
    expect(runBusy(done.a)).toBe(false);
  });

  it("is busy while an approval waits, even before the first delta", () => {
    const pending = applyPiEvent(runs, "a", {
      type: "tool_approval_request",
      approvalId: "ap-a",
      title: "t",
      message: "m",
    });
    expect(runBusy(pending.a)).toBe(true);
    expect(runBusy(pending.b)).toBe(false);
  });

  it("stays busy on a cancelled turn that still has an open approval", () => {
    // `cancel` clears liveness but never drops an approval silently, so the
    // scalar the composer subscribes to must stay true for that session.
    const pending = applyPiEvent(runs, "a", {
      type: "tool_approval_request",
      approvalId: "ap-a",
      title: "t",
      message: "m",
    });
    expect(runBusy({ ...pending.a, active: false })).toBe(true);
  });
});

describe("approvalFor", () => {
  it("finds an approval only inside its own session", () => {
    const withA = applyPiEvent(runs, "a", {
      type: "tool_approval_request",
      approvalId: "ap-a",
      title: "t",
      message: "m",
    });
    expect(approvalFor(withA, "a", "ap-a")?.title).toBe("t");
    expect(approvalFor(withA, "b", "ap-a")).toBeUndefined();
    expect(approvalFor(withA, "a", "missing")).toBeUndefined();
  });
});

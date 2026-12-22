import { useVirtualizer } from "@tanstack/react-virtual";
import { Check, CheckCheck, MessageSquare, ShieldAlert, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { ProjectSettingsView } from "@/components/project/project-settings-view";
import { useT } from "@/lib/i18n";
import { useApp } from "@/lib/store";
import type { SessionTask } from "@/lib/tasks";
import { initials } from "@/lib/utils";
import { Composer } from "./composer";
import { ComposerTasksPill } from "./composer-tasks-pill";
import { EmptyState } from "./empty-state";
import { MessageItem } from "./message-item";
import { PreviewDrawer } from "./preview-drawer";
import { SelectionPopover } from "./selection-popover";
import { SideQuestionCard } from "./side-question-card";
import { TaskOutputDrawer } from "./task-output-drawer";

/**
 * Rows below this count are cheap enough to render eagerly, and eager rendering
 * keeps `Ctrl+F`/text selection working over the whole transcript. Above it the
 * list is windowed with dynamic row measurement.
 *
 * The project has no DOM test harness (vitest runs `environment: "node"`), so the
 * windowed branch is not covered by tests; the threshold keeps the common,
 * testable path — a handful of messages — on the plain list.
 */
const VIRTUALIZE_THRESHOLD = 40;

/** A stable empty list: a fresh `[]` every render would re-subscribe forever. */
const NO_TASKS: SessionTask[] = [];

export function ChatWorkspace() {
  const { t } = useT();
  const messages = useApp((state) => state.messages);
  const activeSessionId = useApp((state) => state.activeSessionId);
  const projectSettingsId = useApp((state) => state.projectSettingsId);
  const sessions = useApp((state) => state.sessions);
  const modelConnections = useApp((state) => state.modelConnections);
  const loadingMessages = useApp((state) => state.loadingMessages);
  const userName = useApp((state) => state.userName);
  const sideQuestions = useApp((state) => state.sideQuestions);
  const pendingSideQuestion = useApp((state) => state.pendingSideQuestion);
  const pendingApproval = useApp((state) =>
    state.currentApproval(state.activeSessionId ?? ""),
  );
  const pendingApprovalCount = useApp((state) =>
    state.activeSessionId
      ? (state.runStates[state.activeSessionId]?.approvals.length ?? 0)
      : 0,
  );
  const uiScale = useApp((state) => state.uiScale);
  const pendingScrollMessageId = useApp((state) => state.pendingScrollMessageId);
  const clearPendingScrollMessage = useApp((state) => state.clearPendingScrollMessage);
  const approveTool = useApp((state) => state.approveTool);
  const bgTasks = useApp((state) =>
    state.activeSessionId
      ? (state.bgTasksBySession[state.activeSessionId] ?? NO_TASKS)
      : NO_TASKS,
  );
  const openTask = useApp((state) => state.openTask);
  const killBackgroundTask = useApp((state) => state.killBackgroundTask);

  const listRef = useRef<HTMLDivElement>(null);
  const endRef = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  const highlightTimerRef = useRef<number | null>(null);
  const [highlightedMessageId, setHighlightedMessageId] = useState<string | null>(null);

  const messageCount = messages.length;
  // Long transcripts are windowed; short ones keep the fully rendered list so
  // in-page find and whole-chat selection still work.
  const virtualize = activeSessionId !== null && messageCount >= VIRTUALIZE_THRESHOLD;

  const virtualizer = useVirtualizer({
    count: messageCount,
    enabled: virtualize,
    getScrollElement: () => listRef.current,
    estimateSize: () => 180,
    overscan: 8,
    getItemKey: (index) => messages[index]?.id ?? index,
  });

  const session = sessions.find((item) => item.id === activeSessionId);
  const modelName =
    modelConnections.find((connection) => connection.id === session?.connectionId)?.name ??
    t("chat.noModel");
  const userInitials = initials(userName);
  const sides = activeSessionId ? (sideQuestions[activeSessionId] ?? []) : [];
  const pendingSide =
    pendingSideQuestion && pendingSideQuestion.sessionId === activeSessionId
      ? pendingSideQuestion
      : null;

  // The answer goes back to the process that asked: the visible chat's own
  // `(sessionId, approvalId)` pair, never a global "first pending approval".
  const decideApproval = (approved: boolean, rememberScope = false) => {
    if (!activeSessionId || !pendingApproval) return;
    void approveTool(activeSessionId, pendingApproval.approvalId, approved, rememberScope);
  };
  const allowSessionScope =
    session?.executionMode === "smart" && pendingApproval?.scope
      ? pendingApproval.scope
      : null;

  // Quick Enter / Escape approval shortcuts when the user is not typing in a field
  // and no modal, sheet, command palette, or popup menu is open above the chat.
  useEffect(() => {
    if (!activeSessionId || !pendingApproval) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.metaKey || event.ctrlKey || event.altKey) return;
      const appState = useApp.getState();
      if (
        appState.commandPaletteOpen ||
        appState.panel !== null ||
        appState.exportChatSessionId !== null ||
        document.querySelector('[role="dialog"], [role="alertdialog"], [role="menu"]') !== null
      ) {
        return;
      }
      const target = event.target as HTMLElement | null;
      const tag = target?.tagName ?? "";
      if (
        tag === "INPUT" ||
        tag === "TEXTAREA" ||
        tag === "SELECT" ||
        tag === "BUTTON" ||
        tag === "A" ||
        target?.isContentEditable
      ) {
        return;
      }
      if (event.key === "Enter") {
        event.preventDefault();
        void approveTool(activeSessionId, pendingApproval.approvalId, true, false);
      } else if (event.key === "Escape") {
        event.preventDefault();
        void approveTool(activeSessionId, pendingApproval.approvalId, false, false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [activeSessionId, pendingApproval, approveTool]);

  useEffect(() => {
    setHighlightedMessageId(null);
    if (highlightTimerRef.current !== null) {
      window.clearTimeout(highlightTimerRef.current);
      highlightTimerRef.current = null;
    }
    if (useApp.getState().pendingScrollMessageId) return;
    stick.current = true;
    const element = listRef.current;
    if (element) element.scrollTop = element.scrollHeight;
  }, [activeSessionId]);

  useEffect(() => {
    return () => {
      if (highlightTimerRef.current !== null) {
        window.clearTimeout(highlightTimerRef.current);
      }
    };
  }, []);

  useEffect(() => {
    if (!pendingScrollMessageId || !activeSessionId) return;
    const targetIndex = messages.findIndex((message) => message.id === pendingScrollMessageId);
    if (targetIndex === -1) return;

    stick.current = false;
    const targetId = pendingScrollMessageId;
    if (virtualize) {
      virtualizer.scrollToIndex(targetIndex, { align: "center" });
    } else {
      requestAnimationFrame(() => {
        const container = listRef.current;
        if (!container) return;
        const nodes = container.querySelectorAll<HTMLElement>("[data-message-id]");
        for (const node of nodes) {
          if (node.dataset.messageId === targetId) {
            node.scrollIntoView({ block: "center", behavior: "smooth" });
            break;
          }
        }
      });
    }

    setHighlightedMessageId(targetId);
    if (highlightTimerRef.current !== null) {
      window.clearTimeout(highlightTimerRef.current);
    }
    highlightTimerRef.current = window.setTimeout(() => {
      setHighlightedMessageId((current) => (current === targetId ? null : current));
      highlightTimerRef.current = null;
    }, 2400);
    clearPendingScrollMessage();
  }, [
    pendingScrollMessageId,
    activeSessionId,
    messages,
    virtualize,
    virtualizer,
    clearPendingScrollMessage,
  ]);

  // The scale effect lives in App, which runs after child effects. Wait one
  // frame so the root font-size is applied before rows measure themselves.
  useEffect(() => {
    const frame = requestAnimationFrame(() => virtualizer.measure());
    return () => cancelAnimationFrame(frame);
  }, [uiScale, virtualizer]);

  useEffect(() => {
    if (!stick.current) return;
    if (virtualize) {
      virtualizer.scrollToIndex(messageCount - 1, { align: "end" });
      // Measurements land after paint; pin once more so streamed growth does not
      // leave the newest line below the fold.
      const frame = requestAnimationFrame(() => {
        const element = listRef.current;
        if (element && stick.current) element.scrollTop = element.scrollHeight;
      });
      return () => cancelAnimationFrame(frame);
    }
    endRef.current?.scrollIntoView({ block: "end" });
  }, [messages, loadingMessages, sideQuestions, pendingSideQuestion, virtualize, virtualizer, messageCount]);

  // Row heights change as text streams in. The virtualizer re-measures its rows
  // on its own, but the scroll offset does not follow; keep the bottom pinned
  // while the user is still stuck to it.
  useEffect(() => {
    if (!virtualize) return;
    const element = listRef.current;
    const spacer = element?.querySelector<HTMLElement>("[data-virtual-spacer]");
    if (!element || !spacer) return;
    const observer = new ResizeObserver(() => {
      if (stick.current) element.scrollTop = element.scrollHeight;
    });
    observer.observe(spacer);
    return () => observer.disconnect();
  }, [virtualize, activeSessionId]);

  return (
    <div className="flex min-w-0 flex-1 flex-col bg-background">
      {projectSettingsId ? (
        <ProjectSettingsView />
      ) : (
        <div className="flex min-h-0 flex-1">
          <div className="flex min-w-0 flex-1 flex-col">
            {activeSessionId ? (
              <div
                ref={listRef}
                onScroll={() => {
                  const element = listRef.current;
                  if (!element) return;
                  const distance =
                    element.scrollHeight - element.scrollTop - element.clientHeight;
                  stick.current = distance < 140;
                }}
                id="message-list"
                className="relative flex-1 overflow-y-auto"
              >
                <div className="mx-auto w-full max-w-[58rem] px-8 pb-6 pt-6">
                  {loadingMessages && messages.length === 0 ? (
                    <MessageSkeleton />
                  ) : messages.length === 0 ? (
                    <div className="flex flex-col items-center justify-center py-28 text-center">
                      <div className="flex size-10 items-center justify-center rounded-xl border border-border bg-card/50 text-muted-foreground">
                        <MessageSquare className="size-4" />
                      </div>
                      <div className="mt-3 text-[0.9375rem] font-medium text-foreground">
                        {t("chat.empty.title")}
                      </div>
                      <p className="mt-1 max-w-[22rem] text-[0.8125rem] leading-relaxed text-muted-foreground">
                        {t("chat.empty.description")}
                      </p>
                    </div>
                  ) : virtualize ? (
                    <div
                      data-virtual-spacer
                      className="virtual-messages relative w-full"
                      style={{ height: virtualizer.getTotalSize() }}
                    >
                      {virtualizer.getVirtualItems().map((item) => {
                        const message = messages[item.index];
                        if (!message) return null;
                        return (
                          <div
                            key={item.key}
                            data-index={item.index}
                            ref={virtualizer.measureElement}
                            className="absolute inset-x-0 top-0 pb-7"
                            style={{ transform: `translateY(${item.start}px)` }}
                          >
                            <MessageItem
                              message={message}
                              modelName={modelName}
                              userInitials={userInitials}
                              highlighted={highlightedMessageId === message.id}
                            />
                          </div>
                        );
                      })}
                    </div>
                  ) : (
                    <div className="space-y-7">
                      {messages.map((message) => (
                        <MessageItem
                          key={message.id}
                          message={message}
                          modelName={modelName}
                          userInitials={userInitials}
                          highlighted={highlightedMessageId === message.id}
                        />
                      ))}
                    </div>
                  )}
                  {!loadingMessages && (sides.length > 0 || pendingSide) ? (
                    <div className="mt-7 space-y-4">
                      {sides.map((side) => (
                        <SideQuestionCard
                          key={side.id}
                          question={side.question}
                          answer={side.answer}
                          createdAt={side.createdAt}
                          sessionId={activeSessionId ?? ""}
                        />
                      ))}
                      {pendingSide ? (
                        <SideQuestionCard
                          question={pendingSide.question}
                          pending
                          sessionId={activeSessionId ?? ""}
                        />
                      ) : null}
                    </div>
                  ) : null}
                  <div ref={endRef} className="h-px" />
                </div>
                <SelectionPopover containerRef={listRef} />
              </div>
            ) : (
              <div className="flex flex-1 flex-col overflow-y-auto">
                <EmptyState />
              </div>
            )}

            {pendingApproval ? (
              <div className="mx-auto w-full max-w-[58rem] px-8 pt-2">
                <div
                  data-testid="approval-banner"
                  className="rounded-xl border border-warning/35 bg-warning/10 px-3.5 py-3"
                >
                  <div className="flex flex-wrap items-start justify-between gap-3">
                    <div className="flex min-w-0 flex-1 items-start gap-2">
                      <ShieldAlert className="mt-0.5 size-4 shrink-0 text-warning" />
                      <div className="min-w-0 flex-1">
                        <div className="flex flex-wrap items-center gap-2 text-[0.8125rem] font-medium text-foreground">
                          <span>{approvalHeading(pendingApproval.title, t)}</span>
                          {pendingApprovalCount > 1 ? (
                            <span
                              data-testid="approval-queue-count"
                              className="rounded bg-warning/20 px-1.5 py-0.5 font-mono text-xs text-warning"
                            >
                              {t("chat.approval.queueCount", { count: pendingApprovalCount - 1 })}
                            </span>
                          ) : null}
                        </div>
                        <p className="mt-0.5 text-[0.8125rem] leading-relaxed text-muted-foreground">
                          {t("chat.approval.description")}
                        </p>
                      </div>
                    </div>
                    <div className="flex shrink-0 flex-wrap items-center gap-1.5">
                      <button
                        type="button"
                        data-testid="approval-allow"
                        onClick={() => decideApproval(true, false)}
                        className="flex h-8 items-center gap-1.5 rounded-md bg-success px-2.5 text-xs font-medium text-success-foreground transition-colors hover:bg-success/90"
                      >
                        <Check className="size-3.5" />
                        {t("chat.approval.allow")}
                      </button>
                      {allowSessionScope ? (
                        <button
                          type="button"
                          data-testid="approval-allow-session"
                          onClick={() => decideApproval(true, true)}
                          className="flex h-8 items-center gap-1.5 rounded-md border border-success/40 bg-success/15 px-2.5 text-xs font-medium text-foreground transition-colors hover:bg-success/25"
                        >
                          <CheckCheck className="size-3.5 text-success" />
                          {approvalScopeLabel(allowSessionScope, t)}
                        </button>
                      ) : null}
                      <button
                        type="button"
                        data-testid="approval-deny"
                        onClick={() => decideApproval(false, false)}
                        className="flex h-8 items-center gap-1.5 rounded-md border border-border/70 px-2.5 text-xs text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
                      >
                        <X className="size-3.5" />
                        {t("chat.approval.deny")}
                      </button>
                    </div>
                  </div>
                  {pendingApproval.message ? (
                    <pre className="mt-2.5 max-h-[140px] w-full overflow-y-auto overflow-x-hidden whitespace-pre-wrap break-words rounded-lg border border-border/60 bg-background/55 px-3 py-2 font-mono text-xs leading-relaxed text-muted-foreground">
                      {pendingApproval.message}
                    </pre>
                  ) : null}
                </div>
              </div>
            ) : null}

            {bgTasks.length > 0 ? (
              <div className="mx-auto w-full max-w-[58rem] px-6">
                <ComposerTasksPill
                  tasks={bgTasks}
                  onOpen={(taskId) => {
                    if (activeSessionId) openTask(activeSessionId, taskId);
                  }}
                  onKill={(taskId) => {
                    if (activeSessionId) void killBackgroundTask(activeSessionId, taskId);
                  }}
                />
              </div>
            ) : null}
            <Composer />
          </div>
          <TaskOutputDrawer />
          <PreviewDrawer />
        </div>
      )}
    </div>
  );
}

function approvalHeading(title: string, t: ReturnType<typeof useT>["t"]): string {
  const raw = /^Allow tool:\s*(.+)$/.exec(title)?.[1]?.trim();
  const tool = raw?.replace(/\s+\((?:smart|manual|readonly|auto)\)$/i, "").trim();
  return tool
    ? t("chat.approval.toolTitle", { tool })
    : t("chat.approval.genericTitle", { title });
}

function approvalScopeLabel(scope: string, t: ReturnType<typeof useT>["t"]): string {
  if (scope === "writes") return t("chat.approval.allowScope.writes");
  if (scope === "bash") return t("chat.approval.allowScope.bash");
  if (scope.startsWith("mcp:")) {
    return t("chat.approval.allowScope.mcp", { server: scope.slice(4) });
  }
  if (scope.startsWith("tool:")) {
    return t("chat.approval.allowScope.tool", { tool: scope.slice(5) });
  }
  return t("chat.approval.allowSession");
}

function MessageSkeleton() {
  return (
    <div className="space-y-7">
      <div className="flex justify-end">
        <div className="h-14 w-[48%] animate-pulse rounded-xl bg-muted/40" />
      </div>
      <div className="flex gap-3">
        <div className="size-6 animate-pulse rounded-md bg-muted/50" />
        <div className="flex-1 space-y-2 pt-1">
          <div className="h-3 w-24 animate-pulse rounded bg-muted/40" />
          <div className="h-3 w-[86%] animate-pulse rounded bg-muted/30" />
          <div className="h-3 w-[74%] animate-pulse rounded bg-muted/30" />
          <div className="h-3 w-[62%] animate-pulse rounded bg-muted/20" />
        </div>
      </div>
    </div>
  );
}

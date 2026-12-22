import {
  AlertTriangle,
  Check,
  ChevronDown,
  Copy,
  Eye,
  FileText,
  GitBranch,
  Image as ImageIcon,
  Loader2,
  Pencil,
  RotateCcw,
} from "lucide-react";
import { useEffect, useState } from "react";
import { toast } from "sonner";
import { LogoMark } from "@/components/brand/logo";
import { Badge } from "@/components/reui/badge";
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@/components/reui/collapsible";
import { isImageAttachment } from "@/lib/api";
import { openContextMenu } from "@/lib/context-menu";
import { unmaskWithVault } from "@/lib/dlp";
import { formatPlural, useT } from "@/lib/i18n";
import { chatPlurals } from "@/lib/i18n/messages/chat";
import { parseLearningProposal } from "@/lib/learning-proposal";
import { parsePlanProposal } from "@/lib/plan-proposal";
import {
  buildSelectedProposalJson,
  defaultLearningSelections,
  retargetLearningKind,
  selectedCount,
  type LearningSelection,
} from "@/lib/learning-proposal-selection";
import { useApp } from "@/lib/store";
import type { ChatMessage, VaultEntry } from "@/lib/types";
import { cn, copyText, formatBytes, formatTime } from "@/lib/utils";
import { ActivityBlock } from "./activity-block";
import { DiffViewer } from "./diff-viewer";
import { Markdown } from "./markdown";
import { StepsCard } from "./steps-card";

const EMPTY_VAULT: VaultEntry[] = [];
const EMPTY_CHECKPOINTS: import("@/lib/types").TurnCheckpoint[] = [];

export function MessageItem({
  message,
  modelName,
  userInitials,
  highlighted = false,
}: {
  message: ChatMessage;
  modelName: string;
  userInitials: string;
  highlighted?: boolean;
}) {
  if (message.role === "user") {
    return (
      <UserMessage message={message} userInitials={userInitials} highlighted={highlighted} />
    );
  }
  return (
    <AssistantMessage message={message} modelName={modelName} highlighted={highlighted} />
  );
}

function UserMessage({
  message,
  userInitials,
  highlighted,
}: {
  message: ChatMessage;
  userInitials: string;
  highlighted: boolean;
}) {
  const { t } = useT();
  const vaultEntries = useApp(
    (state) => state.sessionVaults[message.sessionId] ?? EMPTY_VAULT,
  );
  const showCloudView = useApp((state) => state.showCloudView);
  const busy = useApp((state) => state.isSessionBusy(message.sessionId));
  const forkSession = useApp((state) => state.forkSession);
  const editAndResendMessage = useApp((state) => state.editAndResendMessage);
  const [editing, setEditing] = useState(false);
  const [editDraft, setEditDraft] = useState(message.content);
  const [submitting, setSubmitting] = useState(false);

  const renderedContent = showCloudView
    ? message.content
    : unmaskWithVault(message.content, vaultEntries);

  const handleSaveEdit = async () => {
    const trimmed = editDraft.trim();
    if (!trimmed || busy || submitting) return;
    setSubmitting(true);
    try {
      setEditing(false);
      await editAndResendMessage(message.sessionId, message.id, trimmed);
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div
      data-message-id={message.id}
      data-highlighted={highlighted ? "true" : undefined}
      className={cn(
        "group flex animate-rise-in justify-end gap-2.5 rounded-xl transition-colors duration-500",
        highlighted && "-mx-2 bg-primary/[0.06] px-2 py-1.5 ring-1 ring-primary/35",
      )}
      onContextMenu={(event) => {
        event.preventDefault();
        openContextMenu({ kind: "message", text: renderedContent }, event);
      }}
    >
      <div className="flex max-w-[78%] flex-col items-end gap-1.5">
        {message.attachments.length > 0 ? (
          <div className="flex flex-wrap justify-end gap-1.5">
            {message.attachments.map((file) => (
              <div
                key={file.path}
                className="flex items-center gap-1.5 rounded-md border border-border/70 bg-card/60 px-2 py-1 text-xs text-muted-foreground"
                title={file.path}
              >
                {isImageAttachment(file.name) ? (
                  <ImageIcon className="size-3.5 text-muted-foreground/70" />
                ) : (
                  <FileText className="size-3.5 text-muted-foreground/70" />
                )}
                <span className="max-w-[180px] truncate">{file.name}</span>
                {file.size ? (
                  <span className="font-mono text-xs text-muted-foreground/50">
                    {formatBytes(file.size)}
                  </span>
                ) : null}
              </div>
            ))}
          </div>
        ) : null}
        {editing ? (
          <div className="w-[min(36rem,72vw)] space-y-2 rounded-xl border border-foreground/25 bg-card p-3">
            <textarea
              autoFocus
              value={editDraft}
              onChange={(event) => setEditDraft(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Escape") {
                  event.preventDefault();
                  event.stopPropagation();
                  setEditing(false);
                  setEditDraft(renderedContent);
                  return;
                }
                if (
                  event.key === "Enter" &&
                  (event.metaKey || event.ctrlKey) &&
                  !event.nativeEvent.isComposing
                ) {
                  event.preventDefault();
                  void handleSaveEdit();
                }
              }}
              rows={3}
              className="w-full resize-y rounded-md border border-border/70 bg-background/60 px-2.5 py-2 text-sm text-foreground outline-none focus:border-ring"
            />
            <div className="flex items-center justify-end gap-1.5">
              <button
                type="button"
                onClick={() => {
                  setEditing(false);
                  setEditDraft(renderedContent);
                }}
                className="rounded px-2.5 py-1 text-xs text-muted-foreground hover:bg-accent hover:text-foreground"
              >
                {t("common.cancel")}
              </button>
              <button
                type="button"
                disabled={!editDraft.trim() || submitting || busy}
                onClick={() => void handleSaveEdit()}
                className="rounded bg-primary px-2.5 py-1 text-xs font-medium text-primary-foreground hover:bg-primary/90 disabled:opacity-50"
              >
                {t("chat.message.editSave")}
              </button>
            </div>
          </div>
        ) : (
          <div className="whitespace-pre-wrap break-words rounded-2xl rounded-br-md border border-border/70 bg-secondary/60 px-3.5 py-2.5 text-[0.9375rem] leading-[1.7] text-foreground">
            {renderedContent}
          </div>
        )}
        <div className="flex items-center gap-1 pr-0.5">
          {!busy && !editing ? (
            <>
              <button
                type="button"
                onClick={() => {
                  setEditDraft(renderedContent);
                  setEditing(true);
                }}
                title={t("chat.message.edit")}
                aria-label={t("chat.message.edit")}
                className="flex size-6 items-center justify-center rounded text-muted-foreground opacity-0 transition-opacity hover:bg-accent hover:text-foreground group-hover:opacity-100 group-focus-within:opacity-100"
              >
                <Pencil className="size-3" />
              </button>
              <button
                type="button"
                onClick={() => void forkSession(message.sessionId, message.id)}
                title={t("chat.message.fork")}
                aria-label={t("chat.message.fork")}
                className="flex size-6 items-center justify-center rounded text-muted-foreground opacity-0 transition-opacity hover:bg-accent hover:text-foreground group-hover:opacity-100 group-focus-within:opacity-100"
              >
                <GitBranch className="size-3" />
              </button>
            </>
          ) : null}
          <span className="text-xs text-muted-foreground/70">
            {formatTime(message.createdAt)}
          </span>
        </div>
      </div>
      <div className="mt-0.5 flex size-7 shrink-0 items-center justify-center rounded-full bg-foreground text-xs font-semibold text-background ring-1 ring-border">
        {userInitials || t("message.userInitialsFallback")}
      </div>
    </div>
  );
}

function proposalScope(kind: string, t: ReturnType<typeof useT>["t"]): string {
  return kind.startsWith("global_")
    ? t("message.proposal.scopeGlobal")
    : t("message.proposal.scopeProject");
}

function proposalKindLabel(kind: string, t: ReturnType<typeof useT>["t"]): string {
  switch (kind) {
    case "global_rule":
      return t("message.proposal.kind.globalRule");
    case "project_rule":
      return t("message.proposal.kind.projectRule");
    case "global_skill":
      return t("message.proposal.kind.globalSkill");
    case "project_skill":
      return t("message.proposal.kind.projectSkill");
    case "global_prompt":
      return t("message.proposal.kind.globalPrompt");
    case "project_prompt":
      return t("message.proposal.kind.projectPrompt");
    default:
      return kind;
  }
}

function AssistantMessage({
  message,
  modelName,
  highlighted,
}: {
  message: ChatMessage;
  modelName: string;
  highlighted: boolean;
}) {
  const { t, locale } = useT();
  const [copied, setCopied] = useState(false);
  const [rollingBack, setRollingBack] = useState(false);
  const [proposalState, setProposalState] = useState<"idle" | "applying" | "error">("idle");
  const [proposalError, setProposalError] = useState<string | null>(null);
  const [selection, setSelection] = useState<Record<number, LearningSelection>>({});
  const applyProposal = useApp((state) => state.applyLearningProposal);
  const addComposerQuote = useApp((state) => state.addComposerQuote);
  const approvedPlans = useApp((state) => state.approvedPlans);
  const approvePlan = useApp((state) => state.approvePlan);
  const revisePlan = useApp((state) => state.revisePlan);
  const forkSession = useApp((state) => state.forkSession);
  const regenerateAssistantMessage = useApp((state) => state.regenerateAssistantMessage);
  const rollbackCheckpoint = useApp((state) => state.rollbackCheckpoint);
  const checkpoints = useApp(
    (state) => state.checkpointsBySession[message.sessionId] ?? EMPTY_CHECKPOINTS,
  );
  const checkpoint = checkpoints.find((cp) => cp.messageId === message.id);
  const appliedReport = useApp((state) => state.appliedProposals[message.id]);
  const hasProject = useApp((state) =>
    Boolean(state.sessions.find((session) => session.id === message.sessionId)?.projectId),
  );
  // The gate belongs to the message's own chat: a learn proposal must not be
  // clickable while *that* session already has a turn in flight.
  const busy = useApp((state) => state.isSessionBusy(message.sessionId));
  const streaming = message.status === "streaming";
  // Only the run's own stream target may borrow the buffer: a placeholder that
  // merely says "streaming" must not show another turn's text.
  const streamTarget = useApp((state) =>
    state.runStates[message.sessionId]?.streamingMessageId === message.id
      ? message.sessionId
      : null,
  );
  // While the turn is live the run buffer is the truth: it survives a chat
  // switch even when the transcript placeholder was reloaded in between.
  const buffered = useApp((state) =>
    streamTarget ? state.bufferedText(streamTarget) : "",
  );
  const runThinking = useApp((state) =>
    streamTarget ? (state.runStates[streamTarget]?.thinking ?? "") : "",
  );
  const vaultEntries = useApp(
    (state) => state.sessionVaults[message.sessionId] ?? EMPTY_VAULT,
  );
  const showCloudView = useApp((state) => state.showCloudView);
  const rawContent = streaming && buffered ? buffered : message.content;
  const rawThinking = streaming && runThinking ? runThinking : (message.thinking ?? "");
  const content = showCloudView ? rawContent : unmaskWithVault(rawContent, vaultEntries);
  const thinking = showCloudView ? rawThinking : unmaskWithVault(rawThinking, vaultEntries);
  const proposalResult =
    !streaming && message.status !== "error" ? parseLearningProposal(content) : null;
  const parsedProposal = proposalResult?.status === "valid" ? proposalResult : null;
  const invalidProposal = proposalResult?.status === "invalid" ? proposalResult : null;
  const afterLearning = proposalResult?.displayContent ?? content;
  const planResult =
    !streaming && message.status !== "error" ? parsePlanProposal(afterLearning) : null;
  const parsedPlan = planResult?.status === "ready" ? planResult.planMarkdown : null;
  const displayContent = (planResult?.displayContent ?? afterLearning).trim();
  const errorText = message.error || content;
  // A turn that failed mid-stream still has an answer to show: render the text
  // and the failure note instead of replacing the whole message with the error.
  const showBody =
    displayContent.length > 0 &&
    (message.status !== "error" || displayContent !== errorText);

  const defaults = parsedProposal
    ? defaultLearningSelections(parsedProposal.proposal.items)
    : [];
  const selections = defaults.map((fallback, index) => selection[index] ?? fallback);
  const chosenCount = selectedCount(selections);
  const projectScopeUnavailable =
    !hasProject &&
    selections.some((item) => item.selected && item.scope === "project");
  const canApply =
    Boolean(parsedProposal) &&
    !appliedReport &&
    !busy &&
    proposalState !== "applying" &&
    chosenCount > 0 &&
    !projectScopeUnavailable;

  const updateSelection = (index: number, patch: Partial<LearningSelection>) => {
    const fallback = defaults[index];
    if (!fallback) return;
    setSelection((current) => ({
      ...current,
      [index]: { ...(current[index] ?? fallback), ...patch },
    }));
  };

  const onCopy = async () => {
    if (await copyText(content)) {
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1600);
    }
  };

  return (
    <div
      data-message-id={message.id}
      data-highlighted={highlighted ? "true" : undefined}
      className={cn(
        "group flex animate-rise-in gap-3 rounded-xl transition-colors duration-500",
        highlighted && "-mx-2 bg-primary/[0.06] px-2 py-1.5 ring-1 ring-primary/35",
      )}
      onContextMenu={(event) => {
        event.preventDefault();
        openContextMenu({ kind: "message", text: content }, event);
      }}
    >
      <LogoMark className="mt-0.5 size-6 rounded-md" />
      <div className="min-w-0 flex-1 pt-0.5">
        <div className="mb-2 flex min-h-5 items-center gap-1.5 text-[0.8125rem]">
          <span className="font-medium text-foreground">G Harness</span>
          <span className="text-border">·</span>
          <span className="truncate text-muted-foreground/85">{modelName}</span>
          <span className="text-border">·</span>
          <span className="shrink-0 text-muted-foreground/70">{formatTime(message.createdAt)}</span>

          {streaming ? (
            <span className="ml-1 flex shrink-0 items-center gap-1 text-primary">
              <Loader2 className="size-3.5 animate-spin" />
              <span className="text-[0.8125rem]">{t("message.streaming")}</span>
            </span>
          ) : null}
          {message.status === "stopped" ? (
            <Badge variant="warning" size="xs" className="ml-1">
              {t("message.stopped")}
            </Badge>
          ) : null}
          {message.status === "error" ? (
            <Badge variant="destructive" size="xs" className="ml-1 gap-1">
              <AlertTriangle className="size-3.5" />
              {t("message.error")}
            </Badge>
          ) : null}

          <div className="ml-auto flex items-center gap-1 opacity-0 transition-opacity group-hover:opacity-100 group-focus-within:opacity-100">
            {!streaming && !busy ? (
              <>
                <button
                  type="button"
                  onClick={() => void regenerateAssistantMessage(message.sessionId, message.id)}
                  title={t("chat.message.regenerate")}
                  aria-label={t("chat.message.regenerate")}
                  className="flex h-8 items-center gap-1 rounded px-2 text-xs text-muted-foreground hover:bg-accent hover:text-foreground"
                >
                  <RotateCcw className="size-3.5" />
                </button>
                <button
                  type="button"
                  onClick={() => void forkSession(message.sessionId, message.id)}
                  title={t("chat.message.fork")}
                  aria-label={t("chat.message.fork")}
                  className="flex h-8 items-center gap-1 rounded px-2 text-xs text-muted-foreground hover:bg-accent hover:text-foreground"
                >
                  <GitBranch className="size-3.5" />
                </button>
              </>
            ) : null}
            <button
              type="button"
              onClick={onCopy}
              disabled={!content}
              className="flex h-8 items-center gap-1 rounded px-2 text-xs text-muted-foreground hover:bg-accent hover:text-foreground disabled:hidden"
            >
              {copied ? <Check className="size-3.5" /> : <Copy className="size-3.5" />}
              {copied ? t("message.copied") : t("message.copy")}
            </button>
          </div>
        </div>

        {message.steps.length > 0 ? <StepsCard steps={message.steps} /> : null}

        <ActivityBlock
          message={thinking ? { ...message, thinking } : message}
          streaming={streaming}
        />

        {showBody ? <Markdown content={displayContent} sessionId={message.sessionId} /> : null}

        {message.status === "error" ? (
          <div className="flex items-start gap-2 rounded-md border border-destructive/25 bg-destructive/10 px-2.5 py-2 text-[0.8125rem] leading-relaxed text-destructive">
            <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
            <span className="min-w-0 whitespace-pre-wrap break-words">{errorText}</span>
          </div>
        ) : !showBody && streaming ? (
          <TypingDots />
        ) : null}

        {invalidProposal ? (
          <div className="mt-2.5 overflow-hidden rounded-lg border border-destructive/30 bg-destructive/5">
            <div className="flex items-start gap-2 px-3 py-2.5">
              <AlertTriangle className="mt-0.5 size-4 shrink-0 text-destructive" />
              <div className="min-w-0 text-[0.8125rem] leading-relaxed">
                <div className="font-medium text-foreground">
                  {t("message.proposal.parseError")}{" "}
                  <span className="font-normal text-muted-foreground">
                    {invalidProposal.error}
                  </span>
                </div>
              </div>
            </div>
            <Collapsible defaultOpen={false} className="border-t border-destructive/20">
              <CollapsibleTrigger className="flex w-full items-center gap-1.5 px-3 py-2 text-left text-xs text-muted-foreground transition-colors hover:text-foreground">
                <ChevronDown className="size-3.5" />
                <span>{t("message.proposal.source")}</span>
              </CollapsibleTrigger>
              <CollapsibleContent>
                <pre className="max-h-[280px] overflow-auto whitespace-pre-wrap break-words border-t border-destructive/20 bg-background/40 px-3 py-2 font-mono text-xs leading-relaxed">{invalidProposal.source}</pre>
              </CollapsibleContent>
            </Collapsible>
          </div>
        ) : null}

        {parsedProposal ? (
          <div className="mt-2.5 overflow-hidden rounded-lg border border-primary/30 bg-primary/5">
            <div className="flex items-start justify-between gap-3 px-3 py-2.5">
              <div className="min-w-0">
                <div className="text-[0.8125rem] font-medium text-foreground">
                  {t("message.proposal.title")}
                </div>
                <p className="mt-0.5 text-[0.8125rem] leading-relaxed text-muted-foreground">
                  {parsedProposal.proposal.summary}
                </p>
              </div>
              <div className="flex shrink-0 items-center gap-1.5">
                <button
                  type="button"
                  onClick={async () => {
                    const filteredJson = buildSelectedProposalJson(
                      parsedProposal.proposal,
                      selections,
                    );
                    if (!filteredJson) return;
                    setProposalState("applying");
                    setProposalError(null);
                    try {
                      await applyProposal(message.sessionId, message.id, filteredJson);
                      setProposalState("idle");
                    } catch (error) {
                      setProposalState("error");
                      setProposalError(
                        error instanceof Error ? error.message : String(error),
                      );
                    }
                  }}
                  disabled={!canApply}
                  className="flex h-8 items-center gap-1.5 rounded-md bg-primary px-2.5 text-xs font-medium text-primary-foreground hover:bg-primary/90 disabled:opacity-50"
                >
                  {proposalState === "applying" ? (
                    <Loader2 className="size-4 animate-spin" />
                  ) : (
                    <Check className="size-4" />
                  )}
                  {appliedReport
                    ? t("message.proposal.applied")
                    : proposalState === "applying"
                      ? t("message.proposal.applying")
                      : t("message.proposal.applySelected", { count: chosenCount })}
                </button>
              </div>
            </div>
            <div className="divide-y divide-border/50 border-t border-border/50">
              {parsedProposal.proposal.items.map((item, index) => {
                const choice = selections[index];
                if (!choice) return null;
                const scopedKind = retargetLearningKind(item.kind, choice.scope);
                const kindLabel = proposalKindLabel(scopedKind, t);
                return (
                  <div key={`${item.kind}-${item.slug ?? index}`} className="px-3 py-2">
                    <div className="flex items-start gap-2">
                      <input
                        type="checkbox"
                        aria-label={t("message.proposal.selectItem", { kind: kindLabel })}
                        checked={choice.selected}
                        disabled={Boolean(appliedReport)}
                        onChange={(event) =>
                          updateSelection(index, { selected: event.target.checked })
                        }
                        className="mt-0.5 size-3.5 shrink-0 accent-primary"
                      />
                      <div className="min-w-0 flex-1">
                        <div className="flex flex-wrap items-center gap-1.5 text-xs">
                          <Badge variant="outline" size="xs">
                            {proposalScope(scopedKind, t)}
                          </Badge>
                          <span className="font-medium text-foreground">{kindLabel}</span>
                          <span className="font-mono text-muted-foreground">
                            {item.operation}
                          </span>
                          {item.slug ? (
                            <span className="font-mono text-muted-foreground">
                              /{item.slug}
                            </span>
                          ) : null}
                        </div>
                        <div className="mt-1.5 flex flex-wrap items-center gap-1.5">
                          <span className="text-xs text-muted-foreground">
                            {t("message.proposal.scopeLabel")}
                          </span>
                          <div className="flex items-center gap-0.5 rounded-md border border-border/60 p-0.5">
                            <button
                              type="button"
                              onClick={() => updateSelection(index, { scope: "global" })}
                              disabled={Boolean(appliedReport)}
                              className={
                                choice.scope === "global"
                                  ? "rounded bg-primary/15 px-1.5 py-0.5 text-xs font-medium text-foreground"
                                  : "rounded px-1.5 py-0.5 text-xs text-muted-foreground hover:text-foreground"
                              }
                            >
                              {t("message.proposal.scopeGlobal")}
                            </button>
                            <button
                              type="button"
                              onClick={() => updateSelection(index, { scope: "project" })}
                              disabled={!hasProject || Boolean(appliedReport)}
                              title={hasProject ? undefined : t("message.proposal.noActiveProject")}
                              className={
                                choice.scope === "project"
                                  ? "rounded bg-primary/15 px-1.5 py-0.5 text-xs font-medium text-foreground"
                                  : "rounded px-1.5 py-0.5 text-xs text-muted-foreground hover:text-foreground disabled:opacity-40"
                              }
                            >
                              {t("message.proposal.scopeProject")}
                            </button>
                          </div>
                        </div>
                        {!hasProject && choice.scope === "project" ? (
                          <div className="mt-1.5 flex flex-wrap items-center gap-1.5 rounded-md border border-warning/30 bg-warning/10 px-2 py-1 text-xs text-warning">
                            <AlertTriangle className="size-3.5 shrink-0" />
                            <span>{t("message.proposal.noActiveProjectSentence")}</span>
                            <button
                              type="button"
                              onClick={() => updateSelection(index, { scope: "global" })}
                              className="font-medium underline underline-offset-2 hover:text-foreground"
                            >
                              {t("message.proposal.switchToGlobal")}
                            </button>
                          </div>
                        ) : null}
                        <p className="mt-1 text-xs leading-relaxed text-muted-foreground">
                          {item.rationale}
                        </p>
                        <Collapsible defaultOpen={false} className="mt-1.5">
                          <CollapsibleTrigger className="flex items-center gap-1 text-xs text-muted-foreground transition-colors hover:text-foreground">
                            <Eye className="size-3.5" />
                            <span>{t("message.proposal.showContent")}</span>
                          </CollapsibleTrigger>
                          <CollapsibleContent>
                            <pre className="mt-1 max-h-[240px] overflow-auto whitespace-pre-wrap break-words rounded-md border border-border/60 bg-background/40 px-2 py-1.5 font-mono text-xs leading-relaxed">{item.content}</pre>
                          </CollapsibleContent>
                        </Collapsible>
                      </div>
                    </div>
                  </div>
                );
              })}
            </div>
            {projectScopeUnavailable ? (
              <div className="border-t border-warning/30 bg-warning/10 px-3 py-2 text-xs text-warning">
                {t("message.proposal.projectUnavailable")}
              </div>
            ) : null}
            {appliedReport ? (
              <div className="border-t border-border/50 px-3 py-2 text-xs text-success">
                {t("message.proposal.appliedSummary", {
                  count: appliedReport.applied,
                  items: formatPlural(appliedReport.applied, chatPlurals.proposalItem, locale),
                })}
              </div>
            ) : null}
            {proposalState === "error" && proposalError ? (
              <div className="border-t border-destructive/30 px-3 py-2 text-xs text-destructive">
                {proposalError}
              </div>
            ) : null}
          </div>
        ) : null}

        {parsedPlan ? (
          <PlanProposalCard
            planMarkdown={parsedPlan}
            sessionId={message.sessionId}
            approved={Boolean(approvedPlans[message.id])}
            busy={busy}
            onApprove={(edited) => void approvePlan(message.sessionId, message.id, edited)}
            onRevise={(feedback) => void revisePlan(message.sessionId, feedback)}
          />
        ) : null}

        {checkpoint && checkpoint.files.length > 0 ? (
          <DiffViewer
            checkpoint={checkpoint}
            busy={rollingBack}
            onRollback={
              !busy
                ? async (cpId) => {
                    setRollingBack(true);
                    try {
                      await rollbackCheckpoint(message.sessionId, cpId);
                    } finally {
                      setRollingBack(false);
                    }
                  }
                : undefined
            }
            onCommentLine={(entry) => {
              const loc =
                entry.lineNumber != null
                  ? `${entry.filePath}:${entry.lineNumber}`
                  : entry.filePath;
              addComposerQuote(
                `Diff comment on \`${loc}\` (\`${entry.lineText.trim()}\`): ${entry.comment}`,
              );
              toast.success(t("chat.diff.commentAdded"));
            }}
            labels={{
              summary: (count) => t("chat.diff.summary", { count }),
              created: t("chat.diff.created"),
              deleted: t("chat.diff.deleted"),
              modified: t("chat.diff.modified"),
              rollback: t("chat.diff.rollback"),
              rollbackConfirm: t("chat.diff.rollbackConfirm"),
              rollingBack: t("chat.diff.rollingBack"),
              addComment: t("chat.diff.addComment"),
              commentPlaceholder: t("chat.diff.commentPlaceholder"),
              commentSubmit: t("chat.diff.commentSubmit"),
              commentCancel: t("chat.diff.commentCancel"),
            }}
          />
        ) : null}
      </div>
    </div>
  );
}

function PlanProposalCard({
  planMarkdown,
  sessionId,
  approved,
  busy,
  onApprove,
  onRevise,
}: {
  planMarkdown: string;
  sessionId: string;
  approved: boolean;
  busy: boolean;
  onApprove: (editedPlan: string) => void;
  onRevise: (feedback: string) => void;
}) {
  const { t } = useT();
  const [editing, setEditing] = useState(false);
  const [planDraft, setPlanDraft] = useState(planMarkdown);
  const [revision, setRevision] = useState("");

  useEffect(() => {
    if (!editing) setPlanDraft(planMarkdown);
  }, [planMarkdown, editing]);

  return (
    <div className="mt-2.5 overflow-hidden rounded-lg border border-border/80 bg-card/60">
      <div className="flex items-center justify-between gap-2 border-b border-border/60 bg-muted/25 px-3 py-2">
        <div className="flex items-center gap-2">
          <FileText className="size-3.5 text-primary" />
          <span className="text-xs font-semibold text-foreground">
            {t("message.plan.title")}
          </span>
          {approved ? (
            <Badge variant="success" size="xs">
              {t("message.plan.approvedBadge")}
            </Badge>
          ) : null}
        </div>
        {!approved ? (
          <button
            type="button"
            onClick={() => setEditing((v) => !v)}
            className="rounded px-2 py-0.5 text-xs font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
          >
            {editing ? t("message.plan.preview") : t("message.plan.edit")}
          </button>
        ) : null}
      </div>

      <div className="px-3 py-2.5">
        {editing && !approved ? (
          <textarea
            value={planDraft}
            onChange={(event) => setPlanDraft(event.target.value)}
            rows={10}
            className="w-full resize-y rounded-md border border-border/70 bg-background/70 px-2.5 py-2 font-mono text-xs leading-relaxed text-foreground outline-none focus:border-ring"
          />
        ) : (
          <Markdown content={planDraft} sessionId={sessionId} />
        )}
      </div>

      {!approved ? (
        <div className="flex flex-wrap items-center gap-2 border-t border-border/60 bg-muted/15 px-3 py-2">
          <input
            type="text"
            value={revision}
            onChange={(event) => setRevision(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter" && revision.trim() && !busy) {
                event.preventDefault();
                onRevise(revision);
                setRevision("");
              }
            }}
            placeholder={t("message.plan.revisePlaceholder")}
            className="min-w-[12rem] flex-1 rounded-md border border-border/70 bg-background/70 px-2.5 py-1 text-xs text-foreground outline-none focus:border-ring"
          />
          <button
            type="button"
            disabled={busy || !revision.trim()}
            onClick={() => {
              onRevise(revision);
              setRevision("");
            }}
            className="rounded-md border border-border/70 px-2.5 py-1 text-xs font-medium text-foreground transition-colors hover:bg-accent disabled:opacity-50"
          >
            {t("message.plan.revise")}
          </button>
          <button
            type="button"
            disabled={busy || !planDraft.trim()}
            onClick={() => {
              setEditing(false);
              onApprove(planDraft);
            }}
            className="rounded-md bg-primary px-3 py-1 text-xs font-medium text-primary-foreground transition-colors hover:bg-primary/90 disabled:opacity-50"
          >
            {t("message.plan.approve")}
          </button>
        </div>
      ) : null}
    </div>
  );
}

function TypingDots() {
  return (
    <div className="flex h-6 items-center gap-1.5">
      {[0, 1, 2].map((index) => (
        <span
          key={index}
          className={cn(
            "size-1.5 animate-pulse-dot rounded-full bg-muted-foreground/45",
            index === 1 && "bg-muted-foreground/60",
            index === 2 && "bg-muted-foreground/75",
          )}
          style={{ animationDelay: `${index * 180}ms` }}
        />
      ))}
    </div>
  );
}

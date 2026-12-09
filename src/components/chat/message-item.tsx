import {
  AlertTriangle,
  Brain,
  Check,
  ChevronDown,
  Copy,
  Eye,
  FileText,
  Image as ImageIcon,
  Loader2,
  Square,
} from "lucide-react";
import { useState } from "react";
import { LogoMark } from "@/components/brand/logo";
import { Badge } from "@/components/reui/badge";
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@/components/reui/collapsible";
import { isImageAttachment } from "@/lib/api";
import { groupToolCalls, toToolItem } from "@/lib/group-tool-calls";
import { parseLearningProposal } from "@/lib/learning-proposal";
import {
  buildSelectedProposalJson,
  defaultLearningSelections,
  retargetLearningKind,
  selectedCount,
  type LearningSelection,
} from "@/lib/learning-proposal-selection";
import { useApp } from "@/lib/store";
import type { ChatMessage } from "@/lib/types";
import { cn, copyText, formatBytes, formatTime, plural } from "@/lib/utils";
import { Markdown } from "./markdown";
import { ReadGroupCard } from "./read-group-card";
import { ToolCallCard } from "./tool-call-card";

export function MessageItem({
  message,
  modelName,
  userInitials,
}: {
  message: ChatMessage;
  modelName: string;
  userInitials: string;
}) {
  if (message.role === "user") {
    return (
      <div className="flex animate-rise-in justify-end gap-2.5">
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
          <div className="whitespace-pre-wrap break-words rounded-2xl rounded-br-md border border-border/70 bg-secondary/60 px-3.5 py-2.5 text-[0.9375rem] leading-[1.7] text-foreground">
            {message.content}
          </div>
          <span className="pr-0.5 text-xs text-muted-foreground/50">
            {formatTime(message.createdAt)}
          </span>
        </div>
        <div className="mt-0.5 flex size-7 shrink-0 items-center justify-center rounded-full bg-gradient-to-br from-[#33415f] to-[#1d2433] text-xs font-semibold text-white ring-1 ring-white/10">
          {userInitials || "Я"}
        </div>
      </div>
    );
  }

  return <AssistantMessage message={message} modelName={modelName} />;
}

function proposalScope(kind: string): string {
  return kind.startsWith("global_") ? "Global" : "Project";
}

function proposalKindLabel(kind: string): string {
  switch (kind) {
    case "global_rule":
      return "Глобальное правило";
    case "project_rule":
      return "Правило проекта";
    case "global_skill":
      return "Глобальный скилл";
    case "project_skill":
      return "Скилл проекта";
    case "global_prompt":
      return "Глобальный промпт";
    case "project_prompt":
      return "Промпт проекта";
    default:
      return kind;
  }
}

function AssistantMessage({ message, modelName }: { message: ChatMessage; modelName: string }) {
  const [copied, setCopied] = useState(false);
  const [proposalState, setProposalState] = useState<"idle" | "applying" | "error">("idle");
  const [proposalError, setProposalError] = useState<string | null>(null);
  const [selection, setSelection] = useState<Record<number, LearningSelection>>({});
  const applyProposal = useApp((state) => state.applyLearningProposal);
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
  const content = streaming && buffered ? buffered : message.content;
  const thinking = streaming && runThinking ? runThinking : (message.thinking ?? "");
  const proposalResult =
    !streaming && message.status !== "error" ? parseLearningProposal(content) : null;
  const parsedProposal = proposalResult?.status === "valid" ? proposalResult : null;
  const invalidProposal = proposalResult?.status === "invalid" ? proposalResult : null;
  const displayContent = (proposalResult?.displayContent ?? content).trim();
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
    <div className="group flex animate-rise-in gap-3">
      <LogoMark className="mt-0.5 size-6 rounded-md" />
      <div className="min-w-0 flex-1 pt-0.5">
        <div className="mb-2 flex min-h-5 items-center gap-1.5 text-[0.8125rem]">
          <span className="font-medium text-foreground">G Harness</span>
          <span className="text-border">·</span>
          <span className="truncate text-muted-foreground/70">{modelName}</span>
          <span className="text-border">·</span>
          <span className="shrink-0 text-muted-foreground/50">{formatTime(message.createdAt)}</span>

          {streaming ? (
            <span className="ml-1 flex shrink-0 items-center gap-1 text-primary">
              <Loader2 className="size-3.5 animate-spin" />
              <span className="text-[0.8125rem]">формирует ответ</span>
            </span>
          ) : null}
          {message.status === "stopped" ? (
            <Badge variant="warning" size="xs" className="ml-1">
              Остановлено
            </Badge>
          ) : null}
          {message.status === "error" ? (
            <Badge variant="destructive" size="xs" className="ml-1 gap-1">
              <AlertTriangle className="size-3.5" />
              Ошибка
            </Badge>
          ) : null}

          <button
            type="button"
            onClick={onCopy}
            disabled={!content}
            className="ml-auto flex h-8 items-center gap-1 rounded px-2 text-xs text-muted-foreground opacity-0 transition-opacity hover:bg-accent hover:text-foreground group-hover:opacity-100 disabled:hidden"
          >
            {copied ? <Check className="size-3.5" /> : <Copy className="size-3.5" />}
            {copied ? "Скопировано" : "Копировать"}
          </button>
        </div>

        {thinking ? (
          <Collapsible defaultOpen={false} className="mb-2">
            <div className="overflow-hidden rounded-md border border-dashed border-border/70 bg-muted/10">
              <CollapsibleTrigger className="flex w-full items-center gap-1.5 px-2.5 py-2 text-left text-[0.8125rem] text-muted-foreground transition-colors hover:text-foreground">
                <Brain className="size-4 text-muted-foreground/60" />
                <span>Размышление</span>
                {streaming ? (
                  <span className="size-1 animate-pulse-dot rounded-full bg-info" />
                ) : null}
                <ChevronDown className="ml-auto size-4 text-muted-foreground/50" />
              </CollapsibleTrigger>
              <CollapsibleContent>
                <div className="max-h-[240px] overflow-y-auto border-t border-dashed border-border/60 px-2.5 py-2 text-[0.8125rem] leading-relaxed text-muted-foreground/85">
                  {thinking}
                </div>
              </CollapsibleContent>
            </div>
          </Collapsible>
        ) : null}

        {groupToolCalls(message.toolCalls.map(toToolItem)).map((group) =>
          group.kind === "read-group" ? (
            <ReadGroupCard key={`read-group-${group.items[0].toolCall.id}`} items={group.items} />
          ) : (
            <ToolCallCard key={group.item.toolCall.id} call={group.item.toolCall} />
          ),
        )}

        {showBody ? <Markdown content={displayContent} sessionId={message.sessionId} /> : null}

        {message.status === "error" ? (
          <div className="flex items-start gap-2 rounded-md border border-destructive/25 bg-destructive/10 px-2.5 py-2 text-[0.8125rem] leading-relaxed text-destructive">
            <Square className="mt-0.5 size-3.5 shrink-0" />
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
                  Не удалось разобрать предложение обучения:{" "}
                  <span className="font-normal text-muted-foreground">
                    {invalidProposal.error}
                  </span>
                </div>
              </div>
            </div>
            <Collapsible defaultOpen={false} className="border-t border-destructive/20">
              <CollapsibleTrigger className="flex w-full items-center gap-1.5 px-3 py-2 text-left text-xs text-muted-foreground transition-colors hover:text-foreground">
                <ChevronDown className="size-3.5" />
                <span>Исходник</span>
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
                  Предложение обучения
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
                    ? "Применено"
                    : proposalState === "applying"
                      ? "Применение…"
                      : `Применить выбранные (${chosenCount})`}
                </button>
              </div>
            </div>
            <div className="divide-y divide-border/50 border-t border-border/50">
              {parsedProposal.proposal.items.map((item, index) => {
                const choice = selections[index];
                if (!choice) return null;
                const scopedKind = retargetLearningKind(item.kind, choice.scope);
                return (
                  <div key={`${item.kind}-${item.slug ?? index}`} className="px-3 py-2">
                    <div className="flex items-start gap-2">
                      <input
                        type="checkbox"
                        aria-label={`Выбрать ${proposalKindLabel(scopedKind)}`}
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
                            {proposalScope(scopedKind)}
                          </Badge>
                          <span className="font-medium text-foreground">
                            {proposalKindLabel(scopedKind)}
                          </span>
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
                          <span className="text-xs text-muted-foreground">Scope:</span>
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
                              Global
                            </button>
                            <button
                              type="button"
                              onClick={() => updateSelection(index, { scope: "project" })}
                              disabled={!hasProject || Boolean(appliedReport)}
                              title={hasProject ? undefined : "В этом чате нет активного проекта"}
                              className={
                                choice.scope === "project"
                                  ? "rounded bg-primary/15 px-1.5 py-0.5 text-xs font-medium text-foreground"
                                  : "rounded px-1.5 py-0.5 text-xs text-muted-foreground hover:text-foreground disabled:opacity-40"
                              }
                            >
                              Project
                            </button>
                          </div>
                        </div>
                        {!hasProject && choice.scope === "project" ? (
                          <div className="mt-1.5 flex flex-wrap items-center gap-1.5 rounded-md border border-warning/30 bg-warning/10 px-2 py-1 text-xs text-warning">
                            <AlertTriangle className="size-3.5 shrink-0" />
                            <span>В этом чате нет активного проекта.</span>
                            <button
                              type="button"
                              onClick={() => updateSelection(index, { scope: "global" })}
                              className="font-medium underline underline-offset-2 hover:text-foreground"
                            >
                              Перевести в Global
                            </button>
                          </div>
                        ) : null}
                        <p className="mt-1 text-xs leading-relaxed text-muted-foreground">
                          {item.rationale}
                        </p>
                        <Collapsible defaultOpen={false} className="mt-1.5">
                          <CollapsibleTrigger className="flex items-center gap-1 text-xs text-muted-foreground transition-colors hover:text-foreground">
                            <Eye className="size-3.5" />
                            <span>Показать текст</span>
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
                Выбранные пункты с Project нельзя применить без активного проекта. Переведите
                их в Global.
              </div>
            ) : null}
            {appliedReport ? (
              <div className="border-t border-border/50 px-3 py-2 text-xs text-success">
                Применено: {appliedReport.applied}{" "}
                {plural(appliedReport.applied, ["пункт", "пункта", "пунктов"])}. Изменения
                записаны и подхватятся на следующем ходу.
              </div>
            ) : null}
            {proposalState === "error" && proposalError ? (
              <div className="border-t border-destructive/30 px-3 py-2 text-xs text-destructive">
                {proposalError}
              </div>
            ) : null}
          </div>
        ) : null}

        {!streaming && content && message.toolCalls.length > 0 ? (
          <div className="mt-2.5 flex items-center gap-3 text-xs text-muted-foreground/45">
            <span className="flex items-center gap-1">
              <span className="size-1 rounded-full bg-success/60" />
              Ответ проверен по MCP-источникам
            </span>
            <span className="font-mono">
              {message.toolCalls.length}{" "}
              {plural(message.toolCalls.length, ["вызов", "вызова", "вызовов"])} MCP
            </span>
          </div>
        ) : null}
      </div>
    </div>
  );
}

function TypingDots() {
  return (
    <div className="flex h-6 items-center gap-1">
      {[0, 1, 2].map((index) => (
        <span
          key={index}
          className={cn(
            "size-1.5 animate-bounce rounded-full bg-muted-foreground/40",
            index === 1 && "bg-muted-foreground/55",
            index === 2 && "bg-muted-foreground/70",
          )}
          style={{ animationDelay: `${index * 120}ms`, animationDuration: "900ms" }}
        />
      ))}
    </div>
  );
}

import {
  AlertTriangle,
  Brain,
  Check,
  ChevronDown,
  FileText,
  Loader2,
  Terminal,
} from "lucide-react";
import { useState } from "react";
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@/components/reui/collapsible";
import {
  formatDuration,
  isTaskTool,
  itemsOf,
  liveActivityLabel,
  summarizeActivity,
  toolServerLabel,
} from "@/lib/activity";
import { useT } from "@/lib/i18n";
import { useApp } from "@/lib/store";
import { toolSummary } from "@/lib/tool-summary";
import type { ChatMessage, ToolCall } from "@/lib/types";
import { cn } from "@/lib/utils";
import { ToolCallDetails } from "./tool-call-details";

function StatusIcon({ status }: { status: string }) {
  const { t } = useT();
  if (status === "running") {
    return (
      <Loader2
        className="size-3.5 shrink-0 animate-spin text-info"
        aria-label={t("activity.status.running")}
      />
    );
  }
  if (status === "error") {
    return (
      <AlertTriangle
        className="size-3.5 shrink-0 text-destructive"
        aria-label={t("activity.status.error")}
      />
    );
  }
  return <Check className="size-3.5 shrink-0 text-success" aria-label={t("activity.status.success")} />;
}

/** One call of the turn: a single row that opens its own details on click. */
function ActivityRow({ call, sessionId }: { call: ToolCall; sessionId: string }) {
  const { t, locale } = useT();
  const [open, setOpen] = useState(false);
  const openTask = useApp((state) => state.openTask);
  const summary = toolSummary(call);
  const duration = formatDuration(call.durationMs ?? 0, locale);
  const serverLabel = toolServerLabel(call, locale);

  return (
    <li className="px-1.5">
      <div className="flex items-center gap-1.5 rounded pr-1 transition-colors hover:bg-accent/30">
        <button
          type="button"
          onClick={() => setOpen((value) => !value)}
          className="flex min-w-0 flex-1 items-center gap-2 px-1.5 py-1.5 text-left"
          aria-expanded={open}
        >
          <StatusIcon status={call.status} />
          <span
            className="shrink-0 font-mono text-xs text-muted-foreground/80"
            title={serverLabel || undefined}
          >
            {call.toolName}
          </span>
          <span
            className="min-w-0 flex-1 truncate font-mono text-xs text-muted-foreground/60"
            title={summary}
          >
            {summary || "—"}
          </span>
          {duration ? (
            <span className="hidden shrink-0 font-mono text-xs tabular-nums text-muted-foreground/45 sm:inline">
              {duration}
            </span>
          ) : null}
          <ChevronDown
            className={cn(
              "size-3.5 shrink-0 text-muted-foreground/40 transition-transform",
              open && "rotate-180",
            )}
          />
        </button>
        {isTaskTool(call) ? (
          <button
            type="button"
            onClick={() => openTask(sessionId, call.id)}
            className="flex h-7 shrink-0 items-center gap-1 rounded px-1.5 text-xs text-muted-foreground/70 transition-colors hover:bg-accent hover:text-foreground"
            title={t("activity.openTaskLog")}
          >
            <Terminal className="size-3.5" />
            <span className="hidden sm:inline">{t("activity.log")}</span>
          </button>
        ) : null}
      </div>
      {open ? (
        <div className="mx-1.5 mb-1.5 mt-0.5 overflow-hidden rounded-md border border-border/55 bg-background/45">
          <ToolCallDetails call={call} />
        </div>
      ) : null}
    </li>
  );
}

/** One closed thinking block, folded into a single line until clicked. */
function ThoughtRow({
  text,
  durationMs,
  streaming,
}: {
  text: string;
  durationMs?: number;
  streaming: boolean;
}) {
  const { t, locale } = useT();
  const [open, setOpen] = useState(false);
  const duration = durationMs ? formatDuration(durationMs, locale) : "";

  return (
    <Collapsible open={open} onOpenChange={setOpen}>
      <CollapsibleTrigger className="flex w-full items-center gap-1.5 px-3 py-1.5 text-left text-xs text-muted-foreground transition-colors hover:text-foreground">
        <Brain className="size-3.5 shrink-0 text-muted-foreground/60" />
        <span className="shrink-0">
          {t("activity.thought")}
          {duration ? ` · ${duration}` : ""}
        </span>
        {streaming ? (
          <span className="size-1 animate-pulse-dot rounded-full bg-info" aria-hidden />
        ) : null}
        <ChevronDown
          className={cn(
            "ml-auto size-3.5 shrink-0 text-muted-foreground/50 transition-transform",
            open && "rotate-180",
          )}
        />
      </CollapsibleTrigger>
      <CollapsibleContent>
        <div className="max-h-[240px] overflow-y-auto whitespace-pre-wrap break-words px-3 pb-2 text-[0.8125rem] leading-relaxed text-muted-foreground/80">
          {text}
        </div>
      </CollapsibleContent>
    </Collapsible>
  );
}

/**
 * The whole turn above its answer: one collapsed line that says what happened,
 * and — when opened — the chronology of steps, tool calls and (optionally) the
 * model's thinking. Replaces the wall of separate cards: a long turn used to be
 * eight screens of them.
 *
 * Thinking is per block: every closed block is its own folded row in its own
 * chronological position, and only the block that is still streaming sits at
 * the end. Toggling the setting off hides thoughts entirely.
 */
export function ActivityBlock({
  message,
  streaming,
}: {
  message: ChatMessage;
  streaming: boolean;
}) {
  const { t, locale } = useT();
  const [open, setOpen] = useState(false);
  const showThinking = useApp((state) => state.showActivityThinking);
  const turnStatus = useApp((state) => state.runStates[message.sessionId]?.turnStatus);
  const items = itemsOf(message);
  const summary = summarizeActivity(message, locale);
  const thinking = (message.thinking ?? "").trim();
  if (items.length === 0 && !thinking && !(streaming && turnStatus)) return null;

  const visible = showThinking ? items : items.filter((item) => item.kind !== "thought");
  const showLiveThinking = showThinking && thinking.length > 0;
  const errors = summary?.errors ?? 0;
  const live = streaming;
  const stepCount = items.filter((item) => item.kind !== "thought").length;

  return (
    <Collapsible open={open} onOpenChange={setOpen} className="mb-2.5">
      <div className="overflow-hidden rounded-lg border border-border/70 bg-card/25">
        <CollapsibleTrigger asChild>
          <button
            type="button"
            data-testid="activity-toggle"
            className="flex w-full items-center gap-2 px-3 py-2 text-left transition-colors hover:bg-accent/35"
          >
            {live ? (
              <Loader2 className="size-3.5 shrink-0 animate-spin text-info" />
            ) : errors > 0 ? (
              <AlertTriangle className="size-3.5 shrink-0 text-destructive" />
            ) : (
              <Check className="size-3.5 shrink-0 text-success" />
            )}
            <span className="min-w-0 flex-1 truncate text-[0.8125rem] text-muted-foreground">
              {live ? (
                <>
                  <span className="text-foreground/80">
                    {liveActivityLabel(message, locale, turnStatus)}
                  </span>
                  {stepCount > 0 ? (
                    <span className="text-muted-foreground/60">
                      {" "}
                      · {t("activity.step", { count: stepCount })}
                    </span>
                  ) : null}
                </>
              ) : (
                <span title={summary?.label}>{summary?.label ?? t("activity.thinking")}</span>
              )}
            </span>
            <ChevronDown
              className={cn(
                "size-4 shrink-0 text-muted-foreground/50 transition-transform",
                open && "rotate-180",
              )}
            />
          </button>
        </CollapsibleTrigger>

        <CollapsibleContent>
          <div className="border-t border-border/60">
            {visible.length > 0 ? (
              <ol className="divide-y divide-border/40 py-0.5">
                {visible.map((item, index) =>
                  item.kind === "note" ? (
                    <li
                      key={`note-${index}-${item.text.slice(0, 16)}`}
                      className="whitespace-pre-wrap break-words px-3 py-2 text-[0.8125rem] leading-relaxed text-muted-foreground/85"
                    >
                      {item.text}
                    </li>
                  ) : item.kind === "thought" ? (
                    <li key={`thought-${index}-${item.text.slice(0, 16)}`}>
                      <ThoughtRow text={item.text} durationMs={item.durationMs} streaming={false} />
                    </li>
                  ) : (
                    <ActivityRow
                      key={item.call.id}
                      call={item.call}
                      sessionId={message.sessionId}
                    />
                  ),
                )}
              </ol>
            ) : null}

            {showLiveThinking ? (
              <div className="border-t border-border/40">
                <ThoughtRow text={thinking} streaming={streaming} />
              </div>
            ) : null}

            {visible.length === 0 && !showLiveThinking ? (
              <div className="flex items-center gap-1.5 px-3 py-2 text-xs text-muted-foreground/60">
                <FileText className="size-3.5" />
                {t("activity.hiddenBySetting")}
              </div>
            ) : null}
          </div>
        </CollapsibleContent>
      </div>
    </Collapsible>
  );
}

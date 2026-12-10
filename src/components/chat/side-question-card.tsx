import { Info, Loader2, MessageCircleQuestion } from "lucide-react";
import { Badge } from "@/components/reui/badge";
import { unmaskWithVault } from "@/lib/dlp";
import { useT } from "@/lib/i18n";
import { useApp } from "@/lib/store";
import type { VaultEntry } from "@/lib/types";
import { formatTime } from "@/lib/utils";
import { Markdown } from "./markdown";

const EMPTY_VAULT: VaultEntry[] = [];

/**
 * `/btw` answer: a separate card in the feed. It never enters the main
 * message history or the context of the next step.
 */
export function SideQuestionCard({
  question,
  answer,
  createdAt,
  pending,
  sessionId,
}: {
  question: string;
  answer?: string;
  createdAt?: string;
  pending?: boolean;
  /** Chat whose project folders a `path:line` link may open. */
  sessionId: string;
}) {
  const { t } = useT();
  const vaultEntries = useApp((state) => state.sessionVaults[sessionId] ?? EMPTY_VAULT);
  const showCloudView = useApp((state) => state.showCloudView);
  const renderedQuestion = showCloudView
    ? question
    : unmaskWithVault(question, vaultEntries);
  const renderedAnswer =
    answer && !showCloudView ? unmaskWithVault(answer, vaultEntries) : answer;
  return (
    <div className="animate-rise-in rounded-xl border border-dashed border-info/35 bg-info/[0.045] px-3.5 py-3">
      <div className="flex flex-wrap items-center gap-1.5 text-xs text-muted-foreground/70">
        <span className="flex size-6 items-center justify-center rounded border border-info/25 bg-info/10 text-info">
          <MessageCircleQuestion className="size-3.5" />
        </span>
        <span className="font-medium text-info/90">{t("sideQuestion.title")}</span>
        <Badge variant="outline" size="xs" className="gap-1 border-info/25 text-info/80">
          <Info className="size-3.5" />
          {t("sideQuestion.notInHistory")}
        </Badge>
        {pending ? (
          <span className="flex items-center gap-1 text-info/80">
            <Loader2 className="size-3.5 animate-spin" />
            {t("sideQuestion.pending")}
          </span>
        ) : createdAt ? (
          <span className="ml-auto font-mono text-xs text-muted-foreground/45">
            {formatTime(createdAt)}
          </span>
        ) : null}
      </div>

      <div className="mt-1.5 text-[0.9375rem] font-medium leading-[1.7] text-foreground/90">
        {renderedQuestion}
      </div>

      {pending ? (
        <div className="mt-2 space-y-1.5">
          <div className="h-2.5 w-[72%] animate-pulse rounded bg-info/15" />
          <div className="h-2.5 w-[54%] animate-pulse rounded bg-info/10" />
        </div>
      ) : renderedAnswer ? (
        <div className="mt-1.5 text-[0.9375rem] leading-[1.7]">
          <Markdown content={renderedAnswer} sessionId={sessionId} />
        </div>
      ) : null}
    </div>
  );
}

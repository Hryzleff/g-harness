import { AlertTriangle, Check, Circle, Loader2, Minus } from "lucide-react";
import { stepsProgress } from "@/lib/activity";
import { useT } from "@/lib/i18n";
import type { PlanStep } from "@/lib/types";
import { cn } from "@/lib/utils";

function StepMarker({ status }: { status: string }) {
  const { t } = useT();
  switch (status) {
    case "done":
      return (
        <Check className="size-3.5 shrink-0 text-success" aria-label={t("steps.status.done")} />
      );
    case "in_progress":
      return (
        <Loader2
          className="size-3.5 shrink-0 animate-spin text-info"
          aria-label={t("steps.status.inProgress")}
        />
      );
    case "failed":
      return (
        <AlertTriangle
          className="size-3.5 shrink-0 text-destructive"
          aria-label={t("steps.status.failed")}
        />
      );
    case "skipped":
      return (
        <Minus
          className="size-3.5 shrink-0 text-muted-foreground/40"
          aria-label={t("steps.status.skipped")}
        />
      );
    default:
      return (
        <Circle
          className="size-3.5 shrink-0 text-muted-foreground/30"
          aria-label={t("steps.status.pending")}
        />
      );
  }
}

/**
 * The live checklist the model keeps through `update_steps`. It is the plan of
 * the current turn, so it renders above the activity and above the answer.
 */
export function StepsCard({ steps }: { steps: PlanStep[] }) {
  const { t } = useT();
  if (steps.length === 0) return null;
  const { done, total } = stepsProgress(steps);
  return (
    <div className="mb-2.5 overflow-hidden rounded-lg border border-border/80 bg-card/35">
      <div className="flex items-center gap-2 border-b border-border/60 px-3 py-2">
        <span className="text-[0.8125rem] font-medium text-foreground/90">{t("steps.title")}</span>
        <span className="font-mono text-xs text-muted-foreground/60">
          {done}/{total}
        </span>
      </div>
      <ol className="divide-y divide-border/40">
        {steps.map((step, index) => (
          <li
            key={`${index}-${step.title}`}
            className="flex items-start gap-2 px-3 py-1.5 text-[0.8125rem] leading-relaxed"
          >
            <span className="mt-0.5 flex size-4 items-center justify-center">
              <StepMarker status={step.status} />
            </span>
            <span
              className={cn(
                "min-w-0 break-words",
                step.status === "in_progress" && "font-medium text-foreground",
                step.status === "pending" && "text-muted-foreground",
                step.status === "failed" && "text-destructive",
                step.status === "skipped" && "text-muted-foreground/50 line-through",
                step.status === "done" && "text-muted-foreground",
              )}
            >
              {step.title}
            </span>
          </li>
        ))}
      </ol>
    </div>
  );
}

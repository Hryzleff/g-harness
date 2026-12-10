import { ChevronUp, Loader2, Terminal } from "lucide-react";
import { useState } from "react";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { formatDuration } from "@/lib/activity";
import { formatPlural, useT } from "@/lib/i18n";
import { chatPlurals } from "@/lib/i18n/messages/chat";
import { runningCount, type SessionTask } from "@/lib/tasks";

function statusDot(task: SessionTask) {
  if (task.status === "running") return <Loader2 className="size-3 animate-spin text-info" />;
  if (task.status === "error") return <span className="size-1.5 rounded-full bg-destructive" />;
  return <span className="size-1.5 rounded-full bg-success/70" />;
}

/**
 * The command tracker above the composer: one compact pill that says how many
 * commands the chat ran, and a popover that opens any of them in the output
 * drawer.
 */
export function ComposerTasksPill({
  tasks,
  onOpen,
}: {
  tasks: SessionTask[];
  onOpen: (taskId: string) => void;
}) {
  const { t, locale } = useT();
  const [open, setOpen] = useState(false);
  if (tasks.length === 0) return null;

  const running = runningCount(tasks);
  const failed = tasks.filter((task) => task.status === "error").length;
  const label =
    running > 0
      ? `${running} ${formatPlural(running, chatPlurals.taskRunning, locale)}`
      : t("tasks.pill.count", { count: tasks.length });

  return (
    <div className="flex items-center px-1 pb-1.5">
      <DropdownMenu open={open} onOpenChange={setOpen}>
        <DropdownMenuTrigger asChild>
          <button
            type="button"
            className="flex h-7 items-center gap-1.5 rounded-full border border-border/80 bg-background/40 px-2.5 text-xs text-muted-foreground transition-colors hover:border-primary/30 hover:text-foreground"
            aria-label={t("tasks.pill.aria", { label })}
          >
            {running > 0 ? (
              <Loader2 className="size-3.5 animate-spin text-info" />
            ) : (
              <Terminal className="size-3.5" />
            )}
            <span>{label}</span>
            {failed > 0 ? (
              <span className="font-mono text-destructive">
                · {t("tasks.pill.failed", { count: failed })}
              </span>
            ) : null}
            <ChevronUp className="size-3 text-muted-foreground/50" />
          </button>
        </DropdownMenuTrigger>
        <DropdownMenuContent side="top" align="start" sideOffset={6} className="w-[360px]">
          <DropdownMenuLabel>{t("tasks.pill.header")}</DropdownMenuLabel>
          {tasks.map((task) => (
            <DropdownMenuItem
              key={task.id}
              onSelect={() => onOpen(task.id)}
              className="items-center gap-2 py-1.5"
            >
              <span className="flex size-3.5 shrink-0 items-center justify-center">
                {statusDot(task)}
              </span>
              <span
                className="min-w-0 flex-1 truncate font-mono text-xs text-foreground/80"
                title={task.command}
              >
                {task.title}
              </span>
              {task.durationMs ? (
                <span className="shrink-0 font-mono text-xs text-muted-foreground/50">
                  {formatDuration(task.durationMs, locale)}
                </span>
              ) : null}
            </DropdownMenuItem>
          ))}
        </DropdownMenuContent>
      </DropdownMenu>
    </div>
  );
}

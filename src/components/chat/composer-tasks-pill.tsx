import { ChevronUp, Loader2, Square, Terminal } from "lucide-react";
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
 * Background tasks tracker aligned with the left edge of the composer:
 * shows only real background processes owned by the Rust host, never
 * synchronous foreground `bash` / `codemode` commands.
 */
export function ComposerTasksPill({
  tasks,
  onOpen,
  onKill,
}: {
  tasks: SessionTask[];
  onOpen: (taskId: string) => void;
  onKill?: (taskId: string) => void;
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
    <div className="flex items-center pt-1.5">
      <DropdownMenu open={open} onOpenChange={setOpen}>
        <DropdownMenuTrigger asChild>
          <button
            type="button"
            data-testid="bg-tasks-pill"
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
        <DropdownMenuContent side="top" align="start" sideOffset={6} className="w-[22.5rem]">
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
                className="min-w-0 flex-1 truncate text-xs text-foreground/90"
                title={task.command}
              >
                {task.title}
              </span>
              {task.durationMs ? (
                <span className="shrink-0 font-mono text-xs text-muted-foreground/50">
                  {formatDuration(task.durationMs, locale)}
                </span>
              ) : null}
              {task.status === "running" && onKill ? (
                <button
                  type="button"
                  onClick={(event) => {
                    event.preventDefault();
                    event.stopPropagation();
                    onKill(task.id);
                  }}
                  aria-label={t("tasks.stopAria", { title: task.title })}
                  title={t("tasks.stop")}
                  className="flex size-6 shrink-0 items-center justify-center rounded text-muted-foreground transition-colors hover:bg-destructive/15 hover:text-destructive"
                >
                  <Square className="size-3 fill-current" />
                </button>
              ) : null}
            </DropdownMenuItem>
          ))}
        </DropdownMenuContent>
      </DropdownMenu>
    </div>
  );
}

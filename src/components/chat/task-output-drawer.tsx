import { Check, Copy, Loader2, Maximize2, Minimize2, Square, Terminal, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Badge } from "@/components/reui/badge";
import { PanelResizeHandle } from "@/components/layout/resize-handle";
import { formatDuration } from "@/lib/activity";
import { useT } from "@/lib/i18n";
import { useApp } from "@/lib/store";
import {
  clampSidebarWidth,
  clampTaskDrawerWidth,
  TASK_DRAWER_DEFAULT_WIDTH,
  taskDrawerWideWidth,
} from "@/lib/panel-widths";
import type { SessionTask } from "@/lib/tasks";
import { cn, copyText, truncate } from "@/lib/utils";

const EMPTY: SessionTask[] = [];

function StatusBadge({ task }: { task: SessionTask }) {
  const { t } = useT();
  if (task.status === "running") {
    return (
      <Badge variant="info" size="xs" className="gap-1">
        <Loader2 className="size-3 animate-spin" />
        {t("tasks.status.running")}
      </Badge>
    );
  }
  if (task.status === "error") {
    return (
      <Badge variant="destructive" size="xs">
        {t("tasks.status.error")}
      </Badge>
    );
  }
  return (
    <Badge variant="success" size="xs" className="gap-1">
      <Check className="size-3" />
      {t("tasks.status.done")}
    </Badge>
  );
}

/** The numbered log: one line, one gutter, and a live tail. */
function OutputLog({ task }: { task: SessionTask }) {
  const { t } = useT();
  const logRef = useRef<HTMLDivElement>(null);
  const stick = useRef(true);

  useEffect(() => {
    stick.current = true;
  }, [task.id]);

  useEffect(() => {
    const element = logRef.current;
    // Only follow the tail while the user is at the bottom: scrolling back
    // through a long build must not be yanked away by the next chunk.
    if (element && stick.current) element.scrollTop = element.scrollHeight;
  }, [task.output]);

  const lines = task.output.split("\n");
  // A trailing newline would render one empty numbered row at the end.
  if (lines.length > 0 && lines[lines.length - 1] === "") lines.pop();

  return (
    <div
      ref={logRef}
      onScroll={() => {
        const element = logRef.current;
        if (!element) return;
        stick.current = element.scrollHeight - element.scrollTop - element.clientHeight < 24;
      }}
      className="min-h-0 flex-1 overflow-auto bg-code px-2 py-2 font-mono text-[0.8125rem] leading-[1.55]"
    >
      {lines.length === 0 ? (
        <div className="px-1 text-xs text-muted-foreground/50">
          {task.status === "running" ? t("tasks.output.waiting") : t("tasks.output.empty")}
        </div>
      ) : (
        lines.map((line, index) => (
          <div key={index} className="flex gap-2">
            <span className="w-8 shrink-0 select-none text-right text-muted-foreground/30">
              {index + 1}
            </span>
            <span
              className={cn(
                "min-w-0 flex-1 whitespace-pre-wrap break-words text-code-foreground",
                task.status === "error" && "text-destructive/90",
              )}
            >
              {line || " "}
            </span>
          </div>
        ))
      )}
    </div>
  );
}

/**
 * The right-hand panel a command opens in: the full log with numbered lines,
 * live while it runs, plus every other command of the chat for one-click
 * switching. Same surface as Antigravity's task output.
 */
export function TaskOutputDrawer() {
  const { t, locale } = useT();
  const sessionId = useApp((state) => state.activeSessionId);
  const bgTasks = useApp((state) =>
    state.activeSessionId ? (state.bgTasksBySession[state.activeSessionId] ?? EMPTY) : EMPTY,
  );
  const commandTasks = useApp((state) =>
    state.activeSessionId ? (state.tasksBySession[state.activeSessionId] ?? EMPTY) : EMPTY,
  );
  const openTaskId = useApp((state) => state.openTaskId);
  const open = useApp((state) => state.taskDrawerOpen);
  const wide = useApp((state) => state.taskDrawerWide);
  const storedWidth = useApp((state) => state.taskDrawerWidth);
  const sidebarWidth = useApp((state) => state.sidebarWidth);
  const viewportWidth = useApp((state) => state.viewportWidth);
  const setTaskDrawerWidth = useApp((state) => state.setTaskDrawerWidth);
  const setTaskDrawerWide = useApp((state) => state.setTaskDrawerWide);
  const closeTaskDrawer = useApp((state) => state.closeTaskDrawer);
  const toggleTaskDrawerWide = useApp((state) => state.toggleTaskDrawerWide);
  const openTask = useApp((state) => state.openTask);
  const killBackgroundTask = useApp((state) => state.killBackgroundTask);
  const [copied, setCopied] = useState(false);
  const [now, setNow] = useState(() => Date.now());

  const tasks = bgTasks.length > 0 ? [...bgTasks, ...commandTasks] : commandTasks;
  const running = tasks.some((task) => task.status === "running");
  useEffect(() => {
    if (!running) return;
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [running]);

  const task = tasks.find((item) => item.id === openTaskId) ?? null;
  if (!open || !task) return null;

  const sidebarRenderWidth = clampSidebarWidth(sidebarWidth, viewportWidth);
  const width = wide
    ? taskDrawerWideWidth(viewportWidth, sidebarRenderWidth)
    : clampTaskDrawerWidth(storedWidth, viewportWidth, sidebarRenderWidth);

  const duration = task.status === "running"
    ? Math.max(0, now - task.startedAt)
    : (task.durationMs ?? 0);

  const onCopy = async () => {
    if (await copyText(task.command)) {
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1600);
    }
  };

  return (
    <aside
      data-testid="task-drawer"
      style={{ width }}
      className="relative flex min-h-0 shrink-0 flex-col border-l border-border/70 bg-card/25"
      aria-label={t("tasks.drawer.title")}
    >
      <PanelResizeHandle
        side="left"
        label={t("tasks.drawer.resize")}
        width={width}
        testId="task-drawer-resize"
        onResize={(next) => {
          // A drag out of the expanded state adopts the dragged width, so the
          // button never snaps the panel back to 42rem afterwards.
          setTaskDrawerWide(false);
          setTaskDrawerWidth(next);
        }}
        onReset={() => {
          setTaskDrawerWide(false);
          setTaskDrawerWidth(TASK_DRAWER_DEFAULT_WIDTH);
        }}
      />
      <div className="flex items-center gap-1 border-b border-border/60 px-2 py-1.5">
        <Terminal className="size-3.5 shrink-0 text-muted-foreground/60" />
        <span className="text-[0.8125rem] font-medium text-foreground/90">
          {t("tasks.drawer.title")}
        </span>
        <span className="ml-auto flex items-center gap-0.5">
          <button
            type="button"
            onClick={toggleTaskDrawerWide}
            className="flex size-7 items-center justify-center rounded text-muted-foreground/60 transition-colors hover:bg-accent hover:text-foreground"
            aria-label={wide ? t("tasks.drawer.collapse") : t("tasks.drawer.expand")}
          >
            {wide ? <Minimize2 className="size-3.5" /> : <Maximize2 className="size-3.5" />}
          </button>
          <button
            type="button"
            onClick={closeTaskDrawer}
            className="flex size-7 items-center justify-center rounded text-muted-foreground/60 transition-colors hover:bg-accent hover:text-foreground"
            aria-label={t("tasks.drawer.close")}
          >
            <X className="size-3.5" />
          </button>
        </span>
      </div>

      {tasks.length > 1 ? (
        <div className="flex gap-1 overflow-x-auto border-b border-border/60 px-2 py-1.5">
          {tasks.map((item) => (
            <button
              key={item.id}
              type="button"
              onClick={() => openTask(sessionId ?? "", item.id)}
              title={item.command}
              className={cn(
                "flex h-6 shrink-0 items-center gap-1 rounded px-2 font-mono text-xs transition-colors",
                item.id === task.id
                  ? "bg-accent text-foreground"
                  : "text-muted-foreground hover:bg-accent/60 hover:text-foreground",
              )}
            >
              {item.status === "running" ? (
                <Loader2 className="size-3 animate-spin text-info" />
              ) : item.status === "error" ? (
                <span className="size-1.5 rounded-full bg-destructive" />
              ) : null}
              <span className="max-w-[10rem] truncate">{item.title}</span>
            </button>
          ))}
        </div>
      ) : null}

      <div className="flex items-start gap-2 border-b border-border/60 px-2.5 py-2">
        <pre
          className="min-w-0 flex-1 overflow-x-auto whitespace-pre-wrap break-words font-mono text-[0.8125rem] leading-relaxed text-foreground/85"
          title={task.command}
        >
          {truncate(task.command, 400)}
        </pre>
        <div className="flex shrink-0 items-center gap-1.5">
          <StatusBadge task={task} />
          {duration > 0 ? (
            <span className="font-mono text-xs text-muted-foreground/60">
              {formatDuration(duration, locale)}
            </span>
          ) : null}
          {task.isBackground && task.status === "running" && sessionId ? (
            <button
              type="button"
              onClick={() => void killBackgroundTask(sessionId, task.id)}
              className="flex h-7 items-center gap-1 rounded border border-destructive/30 px-2 text-xs text-destructive transition-colors hover:bg-destructive/15"
              aria-label={t("tasks.stopAria", { title: task.title })}
            >
              <Square className="size-3 fill-current" />
              {t("tasks.stop")}
            </button>
          ) : null}
          <button
            type="button"
            onClick={onCopy}
            disabled={!task.command}
            className="flex h-7 items-center gap-1 rounded px-1.5 text-xs text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:hidden"
          >
            {copied ? <Check className="size-3.5" /> : <Copy className="size-3.5" />}
            {copied ? t("tasks.drawer.copied") : t("tasks.drawer.copy")}
          </button>
        </div>
      </div>

      <div className="flex min-h-0 flex-1 flex-col">
        <OutputLog task={task} />
      </div>

      {tasks.length > 1 ? (
        <div className="max-h-[12rem] shrink-0 overflow-y-auto border-t border-border/60">
          <div className="px-2.5 py-1 text-xs uppercase tracking-[0.1em] text-muted-foreground/50">
            {t("tasks.drawer.allCommands")}
          </div>
          {tasks.map((item) => (
            <button
              key={item.id}
              type="button"
              onClick={() => openTask(sessionId ?? "", item.id)}
              className={cn(
                "flex w-full items-center gap-2 px-2.5 py-1 text-left transition-colors hover:bg-accent/40",
                item.id === task.id && "bg-accent/30",
              )}
            >
              <span className="flex size-3 shrink-0 items-center justify-center">
                {item.status === "running" ? (
                  <Loader2 className="size-3 animate-spin text-info" />
                ) : item.status === "error" ? (
                  <span className="size-1.5 rounded-full bg-destructive" />
                ) : (
                  <Check className="size-3 text-success/70" />
                )}
              </span>
              <span className="min-w-0 flex-1 truncate font-mono text-xs text-muted-foreground">
                {item.title}
              </span>
            </button>
          ))}
        </div>
      ) : null}
    </aside>
  );
}

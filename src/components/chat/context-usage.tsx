import { Gauge, Loader2, Scissors, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { Sheet, SheetContent } from "@/components/ui/sheet";
import type { ContextStats } from "@/lib/types";
import { cn, formatCompact, formatNumber, formatShare } from "@/lib/utils";

const SEGMENT_META: Record<string, { label: string; bar: string; dot: string }> = {
  messages: { label: "Сообщения", bar: "bg-primary", dot: "bg-primary" },
  tools: { label: "Схемы инструментов", bar: "bg-info", dot: "bg-info" },
  system: { label: "Системный промпт", bar: "bg-success", dot: "bg-success" },
  skills: { label: "Skills", bar: "bg-warning", dot: "bg-warning" },
  compaction: {
    label: "Буфер автосжатия",
    bar: "bg-muted-foreground/40",
    dot: "bg-muted-foreground/50",
  },
  free: { label: "Свободно", bar: "bg-muted-foreground/25", dot: "bg-muted-foreground/40" },
};

function segmentMeta(key: string) {
  return SEGMENT_META[key] ?? { label: key, bar: "bg-border", dot: "bg-border" };
}

function ringTone(percent: number | null | undefined): string {
  if (percent == null) return "text-muted-foreground/50";
  if (percent >= 95) return "text-destructive";
  if (percent >= 80) return "text-warning";
  return "text-primary";
}

export function ContextUsage({
  stats,
  loading,
  streaming,
  onCompact,
}: {
  stats: ContextStats | null;
  loading: boolean;
  streaming: boolean;
  onCompact: () => Promise<void>;
}) {
  const [open, setOpen] = useState(false);
  const [reportOpen, setReportOpen] = useState(false);
  const wrapperRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: MouseEvent) => {
      if (!wrapperRef.current?.contains(event.target as Node)) setOpen(false);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") setOpen(false);
    };
    document.addEventListener("mousedown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("mousedown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [open]);

  const percent = stats?.percent ?? null;
  const used = stats?.usedTokens ?? 0;
  const window = stats?.contextWindow ?? null;
  const tone = ringTone(percent);
  const alert =
    percent != null && percent >= 95
      ? "critical"
      : percent != null && percent >= 80
        ? "warn"
        : "normal";
  // The pill stays a single number: the full window and the breakdown live in
  // the tooltip and the report, never in the composer row.
  const label = stats
    ? window
      ? formatShare(percent)
      : `~${formatCompact(used)}`
    : loading
      ? "…"
      : "—";
  const detail = stats
    ? window
      ? `Контекст: ${formatShare(percent)} из ${formatCompact(window)} (~${formatCompact(used)} токенов)`
      : `Контекст: ~${formatCompact(used)} токенов, окно модели неизвестно`
    : "Контекст текущей сессии";

  return (
    <div ref={wrapperRef} className="relative flex items-center">
      <button
        type="button"
        onClick={() => setOpen((value) => !value)}
        className={cn(
          "flex h-8 items-center gap-1 rounded-full border border-border/70 bg-background/35 pl-1.5 pr-2 text-xs text-muted-foreground transition-colors hover:border-primary/30 hover:text-foreground",
          open && "border-primary/35 bg-accent/50 text-foreground",
          alert === "warn" && "border-warning/35 bg-warning/5 text-warning",
          alert === "critical" && "border-destructive/40 bg-destructive/5 text-destructive",
        )}
        title={detail}
        aria-label={detail}
        aria-expanded={open}
      >
        <ContextRing percent={percent} tone={tone} />
        <span className="font-mono text-[0.75rem] tabular-nums">{label}</span>
      </button>

      {open ? (
        <div className="absolute bottom-[calc(100%+8px)] right-0 z-40 w-[324px] overflow-hidden rounded-xl border border-border bg-popover text-popover-foreground shadow-[0_22px_60px_-24px_rgba(0,0,0,0.65)]">
          <div className="flex items-start justify-between gap-3 border-b border-border/70 px-3 py-2.5">
            <div className="min-w-0">
              <div className="truncate text-[0.8125rem] font-medium text-foreground">
                Использовано контекста{" "}
                {percent != null ? formatShare(percent) : `~${formatCompact(used)} токенов`}
              </div>
              {stats?.estimated ? (
                <div className="mt-0.5 text-[0.8125rem] text-muted-foreground/60">
                  Оценка до первого ответа модели
                </div>
              ) : null}
            </div>
            <div className="shrink-0 font-mono text-xs tabular-nums text-muted-foreground">
              ~{formatCompact(used)} / {window ? formatCompact(window) : "—"}
            </div>
            <button
              type="button"
              onClick={() => setOpen(false)}
              className="-mr-1.5 flex size-8 shrink-0 items-center justify-center rounded text-muted-foreground/50 hover:bg-accent hover:text-foreground"
              aria-label="Закрыть"
            >
              <X className="size-4" />
            </button>
          </div>

          <div className="px-3 pt-2.5">
            <SegmentBar segments={stats?.segments ?? []} />
          </div>

          <div className="space-y-1 px-3 py-2.5">
            {(stats?.segments ?? []).map((segment) => {
              const meta = segmentMeta(segment.key);
              return (
                <div key={segment.key} className="flex items-center gap-2 text-xs">
                  <span className={cn("size-1.5 shrink-0 rounded-full", meta.dot)} />
                  <span className="min-w-0 flex-1 truncate text-muted-foreground">
                    {meta.label}
                  </span>
                  <span className="shrink-0 font-mono tabular-nums text-foreground/75">
                    ~{formatCompact(segment.tokens)}
                  </span>
                  <span className="w-10 shrink-0 text-right font-mono tabular-nums text-muted-foreground/60">
                    {formatShare(segment.percent)}
                  </span>
                </div>
              );
            })}
            {!stats ? (
              <div className="py-2 text-center text-[0.8125rem] text-muted-foreground/60">
                {loading ? "Считаем контекст…" : "Нет данных о контексте"}
              </div>
            ) : null}
          </div>

          <button
            type="button"
            onClick={() => {
              setOpen(false);
              setReportOpen(true);
            }}
            className="flex w-full items-center justify-between border-t border-border/70 px-3 py-2.5 text-left text-[0.8125rem] text-muted-foreground transition-colors hover:bg-accent/40 hover:text-foreground"
          >
            Открыть полный отчёт о контексте
            <Gauge className="size-3.5" />
          </button>
        </div>
      ) : null}

      <ContextReport
        open={reportOpen}
        onOpenChange={setReportOpen}
        stats={stats}
        streaming={streaming}
        onCompact={onCompact}
      />
    </div>
  );
}

function ContextRing({ percent, tone }: { percent: number | null; tone: string }) {
  const radius = 6;
  const circumference = 2 * Math.PI * radius;
  const filled = Math.min(100, Math.max(0, percent ?? 0));
  return (
    <svg viewBox="0 0 16 16" className="size-4 -rotate-90" aria-hidden>
      <circle
        cx="8"
        cy="8"
        r={radius}
        fill="none"
        stroke="currentColor"
        strokeWidth="2"
        className="text-border"
      />
      <circle
        cx="8"
        cy="8"
        r={radius}
        fill="none"
        stroke="currentColor"
        strokeWidth="2"
        strokeLinecap="round"
        strokeDasharray={circumference}
        strokeDashoffset={circumference * (1 - filled / 100)}
        className={cn("transition-[stroke-dashoffset] duration-300", tone)}
      />
    </svg>
  );
}

function SegmentBar({ segments }: { segments: ContextStats["segments"] }) {
  const total = segments.reduce(
    (sum, segment) => sum + Math.max(0, segment.percent ?? 0),
    0,
  );
  if (total <= 0) {
    return <div className="h-2 w-full rounded-full bg-muted/50" />;
  }
  return (
    <div className="flex h-2 w-full gap-px overflow-hidden rounded-full bg-muted/40 ring-1 ring-inset ring-border/50">
      {segments.map((segment) => {
        const share = Math.max(0, segment.percent ?? 0);
        if (share <= 0) return null;
        return (
          <div
            key={segment.key}
            className={segmentMeta(segment.key).bar}
            style={{ width: `${(share / total) * 100}%` }}
            title={segmentMeta(segment.key).label}
          />
        );
      })}
    </div>
  );
}

function ContextReport({
  open,
  onOpenChange,
  stats,
  streaming,
  onCompact,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  stats: ContextStats | null;
  streaming: boolean;
  onCompact: () => Promise<void>;
}) {
  const [compacting, setCompacting] = useState(false);
  const usage = stats?.usage;
  const percent = stats?.percent ?? 0;
  const window = stats?.contextWindow ?? null;
  const autoCompactAt =
    window != null ? window - (stats?.compactionReserveTokens ?? 0) : null;
  const compactable = percent >= 80;

  const runCompact = async () => {
    setCompacting(true);
    try {
      await onCompact();
    } finally {
      setCompacting(false);
    }
  };

  return (
    <Sheet open={open} onOpenChange={onOpenChange}>
      <SheetContent
        title="Полный отчёт о контексте"
        description={
          stats?.estimated
            ? "Точные токены pi ещё не передал: значения рассчитаны по собранному промпту."
            : "Usage-метрики последнего ответа pi; разбивка и тяжёлые блоки — оценки по сохранённому тексту."
        }
        icon={<Gauge className="size-4" />}
        className="max-w-[42.5rem]"
        footer={
          <div className="flex items-center justify-between gap-4">
            <div className="min-w-0 text-[0.8125rem] leading-relaxed text-muted-foreground">
              {compactable && !streaming ? (
                "Компакция выполняется внутри активного ответа pi."
              ) : autoCompactAt != null ? (
                <>
                  Автосжатие pi стартует около{" "}
                  <span className="font-mono text-foreground/75">
                    {formatCompact(Math.max(0, autoCompactAt))}
                  </span>{" "}
                  токенов.
                </>
              ) : (
                "Окно модели неизвестно, порог автосжатия не рассчитывается."
              )}
            </div>
            <Button
              size="sm"
              variant={compactable ? "default" : "outline"}
              className="h-8 shrink-0 px-2.5 text-xs"
              onClick={() => void runCompact()}
              disabled={!stats || !compactable || !streaming || compacting}
              title={
                !streaming
                  ? "Компакция выполняется внутри активного ответа pi"
                  : undefined
              }
            >
              {compacting ? (
                <Loader2 className="size-3.5 animate-spin" />
              ) : (
                <Scissors className="size-3.5" />
              )}
              Запустить /compact
            </Button>
          </div>
        }
      >
        {stats ? (
          <div className="space-y-5">
            <section>
              <div className="flex items-baseline justify-between gap-3">
                <div className="text-[0.9375rem] font-semibold text-foreground">
                  {stats.percent != null
                    ? `${formatShare(stats.percent)} контекста использовано`
                    : `~${formatCompact(stats.usedTokens)} токенов в контексте`}
                </div>
                <div className="font-mono text-[0.8125rem] tabular-nums text-muted-foreground">
                  ~{formatCompact(stats.usedTokens)} /{" "}
                  {window ? formatCompact(window) : "неизвестно"}
                </div>
              </div>
              <div className="mt-2">
                <SegmentBar segments={stats.segments} />
              </div>
              <div className="mt-2.5 grid grid-cols-2 gap-x-4 gap-y-1">
                {stats.segments.map((segment) => {
                  const meta = segmentMeta(segment.key);
                  return (
                    <div
                      key={segment.key}
                      className="flex items-center gap-2 text-xs"
                    >
                      <span className={cn("size-1.5 shrink-0 rounded-full", meta.dot)} />
                      <span className="min-w-0 flex-1 truncate text-muted-foreground">
                        {meta.label}
                      </span>
                      <span className="shrink-0 font-mono tabular-nums text-foreground/75">
                        ~{formatCompact(segment.tokens)}
                      </span>
                    </div>
                  );
                })}
              </div>
            </section>

            <section>
              <h3 className="text-xs font-medium uppercase tracking-[0.09em] text-muted-foreground/60">
                Статистика сессии
              </h3>
              <div className="mt-2 grid grid-cols-3 gap-1.5">
                <StatTile label="Input" value={usage?.inputTokens ?? 0} />
                <StatTile label="Output" value={usage?.outputTokens ?? 0} />
                <StatTile label="Cache Read" value={usage?.cacheReadTokens ?? 0} />
                <StatTile label="Cache Write" value={usage?.cacheWriteTokens ?? 0} />
                <StatTile label="Turns" value={usage?.turns ?? 0} plain />
                <StatTile label="Tool calls" value={usage?.toolCalls ?? 0} plain />
              </div>
              {usage?.totalCost != null ? (
                <div className="mt-1.5 flex items-center justify-between rounded-md border border-border/60 bg-card/40 px-2.5 py-1.5 text-xs">
                  <span className="text-muted-foreground">Стоимость сессии</span>
                  <span className="font-mono tabular-nums text-foreground/80">
                    ${usage.totalCost.toFixed(4)}
                  </span>
                </div>
              ) : null}
            </section>

            <section>
              <div className="flex items-baseline justify-between gap-3">
                <h3 className="text-xs font-medium uppercase tracking-[0.09em] text-muted-foreground/60">
                  Самые тяжёлые блоки истории
                </h3>
                <span className="font-mono text-xs text-muted-foreground/50">
                  {stats.topItems.length}
                </span>
              </div>
              <div className="mt-2 overflow-hidden rounded-lg border border-border/70">
                <div className="grid grid-cols-[minmax(0,1fr)_minmax(0,4.5rem)_minmax(0,4.5rem)] gap-2 border-b border-border/70 bg-muted/25 px-2.5 py-1.5 text-xs uppercase tracking-[0.07em] text-muted-foreground/60">
                  <span className="min-w-0 truncate">Блок</span>
                  <span className="min-w-0 truncate text-right">Токены</span>
                  <span className="min-w-0 truncate text-right">Символы</span>
                </div>
                {stats.topItems.length === 0 ? (
                  <div className="px-2.5 py-4 text-center text-xs text-muted-foreground/60">
                    В истории пока нет сообщений и результатов инструментов.
                  </div>
                ) : (
                  stats.topItems.map((item, index) => (
                    <div
                      key={`${item.source}-${index}-${item.label}`}
                      className="grid grid-cols-[minmax(0,1fr)_minmax(0,4.5rem)_minmax(0,4.5rem)] items-center gap-2 border-b border-border/40 px-2.5 py-1.5 last:border-b-0"
                    >
                      <div className="min-w-0">
                        <div className="flex items-center gap-1.5">
                          <span
                            className={cn(
                              "shrink-0 rounded px-1 py-px font-mono text-xs uppercase tracking-[0.04em]",
                              item.source === "tool"
                                ? "bg-info/10 text-info"
                                : "bg-primary/10 text-primary",
                            )}
                          >
                            {item.source === "tool" ? "tool" : "msg"}
                          </span>
                          <span className="truncate text-xs text-foreground/85">
                            {item.label}
                          </span>
                        </div>
                        {item.path ? (
                          <div className="mt-0.5 truncate font-mono text-xs text-muted-foreground/50">
                            {item.path}
                          </div>
                        ) : null}
                      </div>
                      <span className="min-w-0 truncate text-right font-mono text-xs tabular-nums text-foreground/75">
                        ~{formatCompact(item.tokens)}
                      </span>
                      <span className="min-w-0 truncate text-right font-mono text-xs tabular-nums text-muted-foreground/60">
                        {formatNumber(item.characters)}
                      </span>
                    </div>
                  ))
                )}
              </div>
            </section>
          </div>
        ) : (
          <div className="flex h-full min-h-[240px] flex-col items-center justify-center gap-2 text-center">
            <Loader2 className="size-4 animate-spin text-muted-foreground/50" />
            <div className="text-[0.8125rem] text-muted-foreground">Считаем контекст…</div>
          </div>
        )}
      </SheetContent>
    </Sheet>
  );
}

function StatTile({
  label,
  value,
  plain = false,
}: {
  label: string;
  value: number;
  plain?: boolean;
}) {
  return (
    <div className="rounded-md border border-border/60 bg-card/40 px-2.5 py-1.5">
      <div className="text-xs uppercase tracking-[0.08em] text-muted-foreground/55">
        {label}
      </div>
      <div className="mt-0.5 font-mono text-[0.8125rem] tabular-nums text-foreground/85">
        {plain ? formatNumber(value) : `~${formatCompact(value)}`}
      </div>
    </div>
  );
}

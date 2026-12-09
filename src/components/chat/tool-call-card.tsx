import {
  Check,
  ChevronDown,
  Code2,
  Copy,
  Database,
  Loader2,
  ShieldCheck,
} from "lucide-react";
import hljs from "highlight.js/lib/core";
import javascript from "highlight.js/lib/languages/javascript";
import sql from "highlight.js/lib/languages/sql";
import { useMemo, useState } from "react";

hljs.registerLanguage("javascript", javascript);
hljs.registerLanguage("sql", sql);
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/reui/collapsible";
import { Badge } from "@/components/reui/badge";
import { DataGrid } from "@/components/reui/data-grid";
import type { ToolCall } from "@/lib/types";
import { cn, copyText, downloadCsv, formatNumber, maskArgs, plural } from "@/lib/utils";

function formatDuration(ms?: number | null): string {
  if (ms == null) return "";
  return ms < 1000 ? `${ms} мс` : `${(ms / 1000).toFixed(1)} с`;
}

export function ToolStatusBadge({ status }: { status: string }) {
  switch (status) {
    case "running":
      return (
        <Badge variant="info" size="sm" className="gap-1">
          <Loader2 className="size-3.5 animate-spin" />
          Выполняется
        </Badge>
      );
    case "success":
      return (
        <Badge variant="success" size="sm" className="gap-1">
          <Check className="size-3.5" />
          Успешно
        </Badge>
      );
    case "error":
      return (
        <Badge variant="destructive" size="sm">
          Ошибка
        </Badge>
      );
    default:
      return <Badge variant="outline" size="sm">{status}</Badge>;
  }
}

export function ToolCallCard({ call }: { call: ToolCall }) {
  const [open, setOpen] = useState(true);
  const [copied, setCopied] = useState(false);

  const args = (call.args ?? {}) as Record<string, unknown>;
  const isCodemode = call.toolName === "codemode";
  const sql = typeof args.sql === "string" ? args.sql : null;
  const code = isCodemode && typeof args.code === "string" ? args.code : null;
  const rest = useMemo(() => {
    const copy = { ...args };
    delete copy.sql;
    if (isCodemode) delete copy.code;
    return maskArgs(copy);
  }, [args, isCodemode]);

  const highlightedSql = useMemo(
    () => (sql ? hljs.highlight(sql, { language: "sql", ignoreIllegals: true }).value : ""),
    [sql],
  );
  const highlightedCode = useMemo(
    () =>
      code ? hljs.highlight(code, { language: "javascript", ignoreIllegals: true }).value : "",
    [code],
  );

  const summary = isCodemode
    ? (code
        ?.split("\n")
        .map((line) => line.trim())
        .find(Boolean)
        ?.slice(0, 64) ?? "JS-скрипт")
    : Object.entries(maskArgs(args))
        .filter(([key]) => key !== "sql")
        .slice(0, 3)
        .map(([key, value]) => `${key}=${String(value).slice(0, 24)}`)
        .join(" · ");

  const copyPayload = sql ?? code;
  const onCopySource = async () => {
    if (!copyPayload) return;
    if (await copyText(copyPayload)) {
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1600);
    }
  };

  return (
    <Collapsible open={open} onOpenChange={setOpen} className="my-2.5">
      <div className="overflow-hidden rounded-lg border border-border/80 bg-card/35">
        <CollapsibleTrigger asChild>
          <button
            type="button"
            className="flex w-full items-center gap-2.5 px-3 py-2.5 text-left transition-colors hover:bg-accent/30"
          >
            <span className="flex size-7 shrink-0 items-center justify-center rounded border border-border bg-background/40 text-muted-foreground">
              {isCodemode ? <Code2 className="size-4" /> : <Database className="size-4" />}
            </span>
            <span className="min-w-0 flex-1">
              <span className="flex items-center gap-1.5">
                <span className="truncate text-[0.8125rem] font-medium text-foreground/90">
                  {call.serverName}
                </span>
                <span className="text-muted-foreground/40">/</span>
                <span className="truncate font-mono text-[0.8125rem] text-muted-foreground">
                  {call.toolName}
                </span>
                {isCodemode ? (
                  <Badge variant="warning" size="xs">
                    Experimental
                  </Badge>
                ) : null}
              </span>
              <span className="mt-0.5 block truncate text-xs text-muted-foreground/60">
                {summary || "MCP-вызов"}
              </span>
            </span>
            <span className="flex shrink-0 items-center gap-1.5">
              <ToolStatusBadge status={call.status} />
              {call.durationMs ? (
                <span className="hidden font-mono text-xs text-muted-foreground/60 sm:inline">
                  {formatDuration(call.durationMs)}
                </span>
              ) : null}
              <ChevronDown
                className={cn(
                  "size-4 text-muted-foreground/60 transition-transform",
                  open && "rotate-180",
                )}
              />
            </span>
          </button>
        </CollapsibleTrigger>

        <CollapsibleContent>
          <div className="space-y-2.5 border-t border-border/60 px-2.5 py-2.5">
            <div>
              <div className="mb-1 flex items-center justify-between">
                <span className="text-xs font-medium uppercase tracking-[0.1em] text-muted-foreground/70">
                  Параметры вызова
                </span>
                {copyPayload ? (
                  <button
                    type="button"
                    onClick={onCopySource}
                    className="flex h-8 items-center gap-1.5 rounded px-1.5 text-xs text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
                  >
                    {copied ? <Check className="size-3.5" /> : <Copy className="size-3.5" />}
                    {copied ? "Скопировано" : isCodemode ? "Копировать JS" : "Копировать SQL"}
                  </button>
                ) : null}
              </div>

              {code ? (
                <pre className="max-h-[360px] overflow-auto rounded-md border border-border/70 bg-[#f7f8fa] px-2.5 py-2 font-mono text-[0.875rem] leading-relaxed dark:bg-[#0b0e14]">
                  <code
                    className="hljs language-javascript"
                    dangerouslySetInnerHTML={{ __html: highlightedCode }}
                  />
                </pre>
              ) : sql ? (
                <pre className="max-h-[260px] overflow-auto rounded-md border border-border/70 bg-[#f7f8fa] px-2.5 py-2 font-mono text-[0.875rem] leading-relaxed dark:bg-[#0b0e14]">
                  <code
                    className="hljs language-sql"
                    dangerouslySetInnerHTML={{ __html: highlightedSql }}
                  />
                </pre>
              ) : (
                <pre className="max-h-[220px] overflow-auto rounded-md border border-border/70 bg-[#f7f8fa] px-2.5 py-2 font-mono text-[0.875rem] leading-relaxed text-muted-foreground dark:bg-[#0b0e14]">
                  {JSON.stringify(rest, null, 2)}
                </pre>
              )}

              {(sql || code) && Object.keys(rest).length > 0 ? (
                <pre className="mt-1.5 max-h-[120px] overflow-auto rounded-md border border-border/60 bg-muted/20 px-2.5 py-1.5 font-mono text-[0.875rem] leading-relaxed text-muted-foreground">
                  {JSON.stringify(rest, null, 2)}
                </pre>
              ) : null}
            </div>

            <div>
              <div className="mb-1 flex items-center justify-between">
                <span className="text-xs font-medium uppercase tracking-[0.1em] text-muted-foreground/70">
                  Результат
                </span>
              </div>

              {call.status === "running" ? (
                <div className="space-y-1.5 rounded-md border border-border/60 bg-muted/15 px-2.5 py-2">
                  {[0, 1, 2].map((row) => (
                    <div
                      key={row}
                      className="h-2.5 animate-pulse rounded bg-muted-foreground/10"
                      style={{ width: `${88 - row * 14}%`, animationDelay: `${row * 90}ms` }}
                    />
                  ))}
                </div>
              ) : call.result?.kind === "table" ? (
                <DataGrid
                  columns={call.result.columns}
                  rows={call.result.rows}
                  maxHeight={280}
                  onExport={() =>
                    downloadCsv(
                      `${call.serverId}-${call.toolName}`,
                      call.result!.columns,
                      call.result!.rows,
                    )
                  }
                />
              ) : call.result ? (
                <pre
                  className={cn(
                    "max-h-[260px] overflow-auto rounded-md border border-border/70 bg-muted/20 px-2.5 py-2 font-mono text-[0.875rem] leading-relaxed text-muted-foreground",
                    isCodemode && "whitespace-pre-wrap break-words",
                  )}
                >
                  {call.result.text ?? JSON.stringify(call.result, null, 2)}
                </pre>
              ) : (
                <div className="rounded-md border border-border/60 bg-muted/15 px-2.5 py-2 text-[0.8125rem] text-muted-foreground">
                  {call.status === "error"
                    ? "Инструмент вернул ошибку. Подробности — в логе вызовов."
                    : "Инструмент не вернул данных."}
                </div>
              )}
            </div>

            <div className="flex items-center justify-between border-t border-border/50 pt-1.5 text-xs text-muted-foreground/60">
              <span className="flex items-center gap-1.5">
                <ShieldCheck className="size-3.5" />
                Режим только чтения
              </span>
              {call.result?.rowCount !== undefined ? (
                <span className="font-mono">
                  {formatNumber(call.result.rowCount)}{" "}
                  {plural(call.result.rowCount, ["строка", "строки", "строк"])}
                </span>
              ) : null}
            </div>
          </div>
        </CollapsibleContent>
      </div>
    </Collapsible>
  );
}

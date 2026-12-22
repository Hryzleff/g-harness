import { Check, Copy } from "lucide-react";
import hljs from "highlight.js/lib/core";
import javascript from "highlight.js/lib/languages/javascript";
import sql from "highlight.js/lib/languages/sql";
import { useMemo, useState } from "react";
import { DataGrid } from "@/components/reui/data-grid";
import { toolServerLabel } from "@/lib/activity";
import { formatPlural, useT } from "@/lib/i18n";
import { chatPlurals } from "@/lib/i18n/messages/chat";
import type { ToolCall } from "@/lib/types";
import { cn, copyText, downloadCsv, formatNumber, maskArgs } from "@/lib/utils";

hljs.registerLanguage("javascript", javascript);
hljs.registerLanguage("sql", sql);

/**
 * The arguments and the result of one call. The activity block renders this
 * under a one-line row, so the details never take space until the user asks.
 */
export function ToolCallDetails({ call }: { call: ToolCall }) {
  const { t, locale } = useT();
  const [copied, setCopied] = useState(false);
  const serverLabel = toolServerLabel(call, locale);

  const args = (call.args ?? {}) as Record<string, unknown>;
  const isCodemode = call.toolName === "codemode";
  const sqlText = typeof args.sql === "string" ? args.sql : null;
  const code = isCodemode && typeof args.code === "string" ? args.code : null;
  const command = !isCodemode && typeof args.command === "string" ? args.command : null;
  const rest = useMemo(() => {
    const copy = { ...args };
    delete copy.sql;
    if (isCodemode) delete copy.code;
    delete copy.command;
    return maskArgs(copy);
  }, [args, isCodemode]);

  const highlightedSql = useMemo(
    () =>
      sqlText ? hljs.highlight(sqlText, { language: "sql", ignoreIllegals: true }).value : "",
    [sqlText],
  );
  const highlightedCode = useMemo(
    () => (code ? hljs.highlight(code, { language: "javascript", ignoreIllegals: true }).value : ""),
    [code],
  );

  const copyPayload = sqlText ?? code ?? command;
  const onCopySource = async () => {
    if (!copyPayload) return;
    if (await copyText(copyPayload)) {
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1600);
    }
  };

  return (
    <div className="space-y-2.5 px-2.5 py-2">
      <div>
        <div className="mb-1 flex items-center justify-between gap-2">
          <div className="flex min-w-0 items-center gap-2">
            <span className="text-xs font-medium uppercase tracking-[0.1em] text-muted-foreground/70">
              {t("tool.callParams")}
            </span>
            {serverLabel ? (
              <span className="truncate font-mono text-xs text-muted-foreground/55">
                {serverLabel}
              </span>
            ) : null}
          </div>
          {copyPayload ? (
            <button
              type="button"
              onClick={onCopySource}
              className="flex h-7 shrink-0 items-center gap-1.5 rounded px-1.5 text-xs text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
            >
              {copied ? <Check className="size-3.5" /> : <Copy className="size-3.5" />}
              {copied ? t("tool.copied") : isCodemode ? t("tool.copyJs") : t("tool.copy")}
            </button>
          ) : null}
        </div>

        {code ? (
          <pre className="max-h-[360px] overflow-auto rounded-md border border-border/70 bg-code px-2.5 py-2 font-mono text-[0.875rem] leading-relaxed">
            <code
              className="hljs language-javascript"
              dangerouslySetInnerHTML={{ __html: highlightedCode }}
            />
          </pre>
        ) : sqlText ? (
          <pre className="max-h-[260px] overflow-auto rounded-md border border-border/70 bg-code px-2.5 py-2 font-mono text-[0.875rem] leading-relaxed">
            <code
              className="hljs language-sql"
              dangerouslySetInnerHTML={{ __html: highlightedSql }}
            />
          </pre>
        ) : command ? (
          <pre className="max-h-[220px] overflow-auto whitespace-pre-wrap break-words rounded-md border border-border/70 bg-code px-2.5 py-2 font-mono text-[0.875rem] leading-relaxed">
            {command}
          </pre>
        ) : (
          <pre className="max-h-[220px] overflow-auto whitespace-pre-wrap break-words rounded-md border border-border/70 bg-code px-2.5 py-2 font-mono text-xs leading-relaxed text-muted-foreground">
            {JSON.stringify(rest, null, 2)}
          </pre>
        )}

        {(code || sqlText || command) && Object.keys(rest).length > 0 ? (
          <pre className="mt-1.5 max-h-[120px] overflow-auto whitespace-pre-wrap break-words rounded-md border border-border/60 bg-muted/20 px-2.5 py-1.5 font-mono text-xs leading-relaxed text-muted-foreground">
            {JSON.stringify(rest, null, 2)}
          </pre>
        ) : null}
      </div>

      <div>
        <span className="mb-1 block text-xs font-medium uppercase tracking-[0.1em] text-muted-foreground/70">
          {t("tool.result")}
        </span>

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
              downloadCsv(`${call.serverId}-${call.toolName}`, call.result!.columns, call.result!.rows)
            }
          />
        ) : call.result ? (
          <pre
            className={cn(
              "max-h-[260px] overflow-auto whitespace-pre-wrap break-words rounded-md border border-border/70 bg-muted/20 px-2.5 py-2 font-mono text-xs leading-relaxed text-muted-foreground",
            )}
          >
            {call.result.text ?? JSON.stringify(call.result, null, 2)}
          </pre>
        ) : (
          <div className="rounded-md border border-border/60 bg-muted/15 px-2.5 py-2 text-[0.8125rem] text-muted-foreground">
            {call.status === "error" ? t("tool.errorEmpty") : t("tool.emptyResult")}
          </div>
        )}
      </div>

      {call.result?.rowCount !== undefined ? (
        <div className="flex items-center justify-end border-t border-border/50 pt-1.5 font-mono text-xs text-muted-foreground/60">
          {formatNumber(call.result.rowCount)}{" "}
          {formatPlural(call.result.rowCount, chatPlurals.tableRow, locale)}
        </div>
      ) : null}
    </div>
  );
}

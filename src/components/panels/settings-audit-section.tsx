import { ClipboardList, Download, RefreshCw, Search } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { toast } from "sonner";
import { Badge } from "@/components/reui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import * as api from "@/lib/api";
import { useT } from "@/lib/i18n";
import type { AuditEvent } from "@/lib/types";

const LIMIT_OPTIONS = [100, 500, 1000] as const;

export function SettingsAuditSection() {
  const { t, locale } = useT();
  const [events, setEvents] = useState<AuditEvent[]>([]);
  const [kinds, setKinds] = useState<string[]>([]);
  const [selectedKind, setSelectedKind] = useState<string>("");
  const [queryInput, setQueryInput] = useState("");
  const [debouncedQuery, setDebouncedQuery] = useState("");
  const [limit, setLimit] = useState<number>(100);
  const [loading, setLoading] = useState(false);
  const [exporting, setExporting] = useState<"csv" | "jsonl" | null>(null);

  useEffect(() => {
    const timer = window.setTimeout(() => {
      setDebouncedQuery(queryInput.trim());
    }, 200);
    return () => window.clearTimeout(timer);
  }, [queryInput]);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const [fetchedEvents, fetchedKinds] = await Promise.all([
        api.listAuditEvents({
          limit,
          kind: selectedKind || undefined,
          query: debouncedQuery || undefined,
        }),
        api.listAuditKinds(),
      ]);
      setEvents(fetchedEvents);
      setKinds(fetchedKinds);
    } catch (error) {
      toast.error(t("settings.audit.loadError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setLoading(false);
    }
  }, [limit, selectedKind, debouncedQuery, t]);

  useEffect(() => {
    void load();
  }, [load]);

  const handleExport = async (format: "csv" | "jsonl") => {
    setExporting(format);
    try {
      const defaultPath = format === "csv" ? "g-harness-audit.csv" : "g-harness-audit.jsonl";
      const filterName = format === "csv" ? "CSV" : "JSON Lines";
      const path = await api.pickSaveFile(defaultPath, filterName, [format]);
      if (!path) return;
      const count = await api.exportAuditLog({
        path,
        format,
        kind: selectedKind || undefined,
        query: debouncedQuery || undefined,
        limit: Math.max(limit, 1000),
      });
      toast.success(t("settings.audit.exportedToast", { count }));
      void load();
    } catch (error) {
      toast.error(t("settings.audit.exportError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setExporting(null);
    }
  };

  return (
    <div className="space-y-4">
      <div className="rounded-xl border border-border/70 bg-card/45 p-4">
        <div className="flex flex-wrap items-center gap-2">
          <div className="relative min-w-[14rem] flex-1">
            <Search className="pointer-events-none absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground/60" />
            <Input
              value={queryInput}
              onChange={(event) => setQueryInput(event.target.value)}
              placeholder={t("settings.audit.searchPlaceholder")}
              className="pl-8"
            />
          </div>

          <select
            value={selectedKind}
            onChange={(event) => setSelectedKind(event.target.value)}
            aria-label={t("settings.audit.allKinds")}
            className="h-9 rounded-md border border-border bg-background px-2.5 text-sm text-foreground outline-none focus:border-ring/60"
          >
            <option value="">{t("settings.audit.allKinds")}</option>
            {kinds.map((kind) => (
              <option key={kind} value={kind}>
                {kind}
              </option>
            ))}
          </select>

          <select
            value={limit}
            onChange={(event) => setLimit(Number(event.target.value))}
            aria-label={t("settings.audit.limitLabel")}
            className="h-9 rounded-md border border-border bg-background px-2.5 text-sm text-foreground outline-none focus:border-ring/60"
          >
            {LIMIT_OPTIONS.map((option) => (
              <option key={option} value={option}>
                {option}
              </option>
            ))}
          </select>

          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => void load()}
            disabled={loading}
          >
            <RefreshCw className={`size-3.5 ${loading ? "animate-spin" : ""}`} />
            {t("settings.audit.refresh")}
          </Button>
        </div>

        <div className="mt-3 flex flex-wrap items-center justify-between gap-2 border-t border-border/50 pt-3">
          <span className="text-xs text-muted-foreground">
            {t("settings.audit.count", { count: events.length })}
          </span>
          <div className="flex items-center gap-2">
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={exporting !== null}
              onClick={() => void handleExport("csv")}
            >
              <Download className="size-3.5" />
              {t("settings.audit.exportCsv")}
            </Button>
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={exporting !== null}
              onClick={() => void handleExport("jsonl")}
            >
              <Download className="size-3.5" />
              {t("settings.audit.exportJsonl")}
            </Button>
          </div>
        </div>
      </div>

      <div className="space-y-1.5">
        {events.map((event) => (
          <div
            key={event.id}
            className="flex items-start gap-2.5 rounded-lg border border-border/60 bg-card/35 px-3 py-2.5"
          >
            <ClipboardList className="mt-0.5 size-3.5 shrink-0 text-muted-foreground/60" />
            <div className="min-w-0 flex-1 space-y-1">
              <div className="flex flex-wrap items-center gap-2">
                <Badge variant="outline" size="xs" className="font-mono">
                  {event.kind}
                </Badge>
                <span className="text-xs text-muted-foreground/70">
                  {new Date(event.createdAt).toLocaleString(locale === "ru" ? "ru-RU" : "en-US")}
                </span>
                {event.sessionId ? (
                  <span className="rounded border border-border/50 px-1.5 py-0.5 font-mono text-xs text-muted-foreground/65">
                    {event.sessionId}
                  </span>
                ) : null}
                {event.projectId ? (
                  <span className="rounded border border-border/50 px-1.5 py-0.5 font-mono text-xs text-muted-foreground/65">
                    {event.projectId}
                  </span>
                ) : null}
              </div>
              <div className="break-words font-mono text-[0.8125rem] text-foreground/85">
                {event.payload || "—"}
              </div>
            </div>
          </div>
        ))}

        {events.length === 0 && !loading ? (
          <div className="rounded-xl border border-dashed border-border/70 py-10 text-center text-[0.8125rem] text-muted-foreground/70">
            {t("settings.audit.empty")}
          </div>
        ) : null}
      </div>
    </div>
  );
}

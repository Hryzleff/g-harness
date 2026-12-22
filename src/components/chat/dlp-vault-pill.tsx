import { Eye, EyeOff, Plus, ShieldCheck, Trash2, X } from "lucide-react";
import { type FormEvent, useEffect, useRef, useState } from "react";
import { Badge } from "@/components/reui/badge";
import { useT } from "@/lib/i18n";
import { useApp } from "@/lib/store";
import type { VaultEntry } from "@/lib/types";
import { cn } from "@/lib/utils";

const EMPTY_VAULT: VaultEntry[] = [];

function sourceLabel(source: string, t: ReturnType<typeof useT>["t"]): string {
  switch (source) {
    case "ner":
      return t("dlp.vault.source.ner");
    case "dlp-pack":
      return t("dlp.vault.source.pack");
    case "table":
      return t("dlp.vault.source.table");
    case "manual":
      return t("dlp.vault.source.manual");
    default:
      return t("dlp.vault.source.regex");
  }
}

export function DlpVaultPill({
  sessionId,
  projectId,
}: {
  sessionId: string | null;
  projectId: string | null;
}) {
  const { t } = useT();
  const [open, setOpen] = useState(false);
  const [term, setTerm] = useState("");
  const [adding, setAdding] = useState(false);
  const wrapperRef = useRef<HTMLDivElement>(null);

  const policy = useApp((state) =>
    projectId
      ? (state.maskingPolicies[projectId] ?? state.globalMaskingPolicy)
      : state.globalMaskingPolicy,
  );
  const entries = useApp((state) =>
    sessionId ? (state.sessionVaults[sessionId] ?? EMPTY_VAULT) : EMPTY_VAULT,
  );
  const showCloudView = useApp((state) => state.showCloudView);
  const toggleShowCloudView = useApp((state) => state.toggleShowCloudView);
  const addVaultTerm = useApp((state) => state.addVaultTerm);
  const removeVaultEntry = useApp((state) => state.removeVaultEntry);
  const clearSessionVault = useApp((state) => state.clearSessionVault);

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: MouseEvent) => {
      if (!wrapperRef.current?.contains(event.target as Node)) setOpen(false);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        setOpen(false);
      }
    };
    document.addEventListener("mousedown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("mousedown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [open]);

  if (!policy.reversible && entries.length === 0) {
    return null;
  }

  const onAdd = async (event: FormEvent) => {
    event.preventDefault();
    const trimmed = term.trim();
    if (!sessionId || !trimmed || adding) return;
    setAdding(true);
    try {
      await addVaultTerm(sessionId, trimmed, "TERM");
      setTerm("");
    } finally {
      setAdding(false);
    }
  };

  return (
    <div ref={wrapperRef} className="relative">
      <button
        type="button"
        onClick={() => setOpen((value) => !value)}
        aria-expanded={open}
        aria-label={t("dlp.vault.pillTitle")}
        title={t("dlp.vault.pillTitle")}
        className={cn(
          "flex h-7 items-center gap-1.5 rounded-md border px-2 text-xs transition-colors",
          showCloudView
            ? "border-warning/50 bg-warning/10 text-warning"
            : entries.length > 0
              ? "border-success/35 bg-success/10 text-success hover:bg-success/15"
              : "border-border/70 bg-secondary/40 text-muted-foreground hover:bg-accent hover:text-foreground",
        )}
      >
        <ShieldCheck className="size-3.5 shrink-0" />
        {entries.length > 0 ? (
          <span className="font-mono tabular-nums">{entries.length}</span>
        ) : null}
        {showCloudView ? (
          <span className="hidden sm:inline">{t("dlp.vault.cloudViewActive")}</span>
        ) : null}
      </button>

      {open ? (
        <div
          role="dialog"
          aria-label={t("dlp.vault.header")}
          className="absolute bottom-full right-0 z-40 mb-2 w-[23rem] max-w-[calc(100vw-2rem)] rounded-xl border border-border bg-popover p-3 text-popover-foreground shadow-xl"
        >
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-1.5">
              <ShieldCheck className="size-4 text-success" />
              <span className="text-xs font-semibold text-foreground">
                {t("dlp.vault.header")}
              </span>
              {entries.length > 0 ? (
                <Badge variant="outline" size="xs" className="font-mono">
                  {entries.length}
                </Badge>
              ) : null}
            </div>
            <div className="flex items-center gap-1.5">
              {sessionId && entries.length > 0 ? (
                <button
                  type="button"
                  onClick={() => void clearSessionVault(sessionId)}
                  aria-label={t("dlp.vault.clear")}
                  title={t("dlp.vault.clear")}
                  className="flex h-7 items-center gap-1 rounded-md border border-border/70 px-2 text-xs text-muted-foreground transition-colors hover:border-destructive/40 hover:bg-destructive/10 hover:text-destructive"
                >
                  <Trash2 className="size-3.5" />
                </button>
              ) : null}
              <button
                type="button"
                onClick={toggleShowCloudView}
                className={cn(
                  "flex h-7 items-center gap-1 rounded-md border px-2 text-xs transition-colors",
                  showCloudView
                    ? "border-warning/50 bg-warning/15 text-warning"
                    : "border-border/70 text-muted-foreground hover:bg-accent hover:text-foreground",
                )}
              >
                {showCloudView ? (
                  <>
                    <EyeOff className="size-3.5" />
                    {t("dlp.vault.showLocalView")}
                  </>
                ) : (
                  <>
                    <Eye className="size-3.5" />
                    {t("dlp.vault.showCloudView")}
                  </>
                )}
              </button>
            </div>
          </div>

          <p className="mt-1.5 text-xs leading-relaxed text-muted-foreground">
            {t("dlp.vault.subtitle")}
          </p>

          <div className="mt-2.5 max-h-52 space-y-1 overflow-y-auto pr-0.5">
            {entries.length === 0 ? (
              <p className="rounded-lg border border-dashed border-border/70 px-2.5 py-3 text-xs leading-relaxed text-muted-foreground">
                {t("dlp.vault.empty")}
              </p>
            ) : (
              entries.map((entry) => (
                <div
                  key={entry.token}
                  className="flex items-center gap-2 rounded-md border border-border/60 bg-background/60 px-2 py-1.5 text-xs"
                >
                  <code className="shrink-0 rounded bg-secondary px-1.5 py-0.5 font-mono text-xs text-foreground/90">
                    {entry.token}
                  </code>
                  <span
                    className="min-w-0 flex-1 truncate text-foreground"
                    title={entry.original}
                  >
                    {entry.original}
                  </span>
                  <span className="shrink-0 text-xs text-muted-foreground/75">
                    {sourceLabel(entry.source, t)}
                  </span>
                  {sessionId ? (
                    <button
                      type="button"
                      onClick={() => void removeVaultEntry(sessionId, entry.token)}
                      aria-label={t("dlp.vault.remove")}
                      title={t("dlp.vault.remove")}
                      className="shrink-0 rounded p-0.5 text-muted-foreground/70 transition-colors hover:bg-accent hover:text-destructive"
                    >
                      <X className="size-3.5" />
                    </button>
                  ) : null}
                </div>
              ))
            )}
          </div>

          {sessionId ? (
            <form onSubmit={onAdd} className="mt-2.5 flex items-center gap-1.5">
              <input
                type="text"
                value={term}
                onChange={(e) => setTerm(e.target.value)}
                placeholder={t("dlp.vault.addPlaceholder")}
                className="h-8 min-w-0 flex-1 rounded-md border border-border bg-background px-2.5 text-xs text-foreground placeholder:text-muted-foreground/60 focus:border-primary focus:outline-none"
              />
              <button
                type="submit"
                disabled={!term.trim() || adding}
                className="flex h-8 shrink-0 items-center gap-1 rounded-md bg-primary px-2.5 text-xs font-medium text-primary-foreground transition-opacity hover:opacity-90 disabled:opacity-40"
              >
                <Plus className="size-3.5" />
                {t("dlp.vault.add")}
              </button>
            </form>
          ) : (
            <p className="mt-2.5 text-xs text-muted-foreground/80">
              {t("dlp.vault.noSessionHint")}
            </p>
          )}
        </div>
      ) : null}
    </div>
  );
}

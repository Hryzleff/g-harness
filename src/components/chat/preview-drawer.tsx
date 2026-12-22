import {
  ArrowLeft,
  ArrowRight,
  ExternalLink,
  Globe,
  Maximize2,
  Minimize2,
  Monitor,
  RotateCw,
  Smartphone,
  Tablet,
  X,
} from "lucide-react";
import { useEffect, useState, type FormEvent } from "react";
import { toast } from "sonner";
import { PanelResizeHandle } from "@/components/layout/resize-handle";
import { openExternalUrl } from "@/lib/api";
import { useT } from "@/lib/i18n";
import { HTML_PREVIEW_SANDBOX, htmlSrcDoc } from "@/lib/markdown-safety";
import {
  clampSidebarWidth,
  clampTaskDrawerWidth,
  TASK_DRAWER_DEFAULT_WIDTH,
  taskDrawerWideWidth,
} from "@/lib/panel-widths";
import { useApp } from "@/lib/store";
import { cn } from "@/lib/utils";

type ViewportMode = "desktop" | "tablet" | "mobile";

/** Normalizes bare localhost / loopback inputs while leaving local paths and http(s) URLs intact. */
export function normalizePreviewAddress(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) return "";
  if (/^https?:\/\//i.test(trimmed)) return trimmed;
  if (/^(?:localhost|127\.0\.0\.1|\[::1\])(?::\d+)?(?:\/.*)?$/i.test(trimmed)) {
    return `http://${trimmed}`;
  }
  return trimmed;
}

function isExternalNonLoopbackUrl(raw: string | undefined): boolean {
  if (!raw) return false;
  try {
    const parsed = new URL(raw);
    const host = parsed.hostname.toLowerCase();
    return host !== "127.0.0.1" && host !== "localhost" && host !== "::1" && host !== "[::1]";
  } catch {
    return false;
  }
}

/**
 * Right-hand built-in Preview / Browser pane for local HTML/SVG files,
 * localhost dev servers, inline HTML previews, and external URLs.
 */
export function PreviewDrawer() {
  const { t } = useT();
  const open = useApp((state) => state.previewDrawerOpen);
  const wide = useApp((state) => state.previewDrawerWide);
  const item = useApp((state) => state.previewItem);
  const historyIndex = useApp((state) => state.previewHistoryIndex);
  const historyLength = useApp((state) => state.previewHistory.length);
  const storedWidth = useApp((state) => state.taskDrawerWidth);
  const sidebarWidth = useApp((state) => state.sidebarWidth);
  const viewportWidth = useApp((state) => state.viewportWidth);
  const activeSessionId = useApp((state) => state.activeSessionId);
  const setTaskDrawerWidth = useApp((state) => state.setTaskDrawerWidth);
  const setPreviewDrawerWide = useApp((state) => state.setPreviewDrawerWide);
  const closePreviewDrawer = useApp((state) => state.closePreviewDrawer);
  const togglePreviewDrawerWide = useApp((state) => state.togglePreviewDrawerWide);
  const openPreviewTarget = useApp((state) => state.openPreviewTarget);
  const previewBack = useApp((state) => state.previewBack);
  const previewForward = useApp((state) => state.previewForward);

  const [viewport, setViewport] = useState<ViewportMode>("desktop");
  const [reloadNonce, setReloadNonce] = useState(0);
  const [address, setAddress] = useState("");

  useEffect(() => {
    if (!item) {
      setAddress("");
      return;
    }
    if (item.kind === "file") {
      setAddress(item.filePath ?? item.url ?? "");
    } else if (item.kind === "url") {
      setAddress(item.url ?? "");
    } else {
      setAddress("");
    }
  }, [item]);

  if (!open) return null;

  const sidebarRenderWidth = clampSidebarWidth(sidebarWidth, viewportWidth);
  const width = wide
    ? taskDrawerWideWidth(viewportWidth, sidebarRenderWidth)
    : clampTaskDrawerWidth(storedWidth, viewportWidth, sidebarRenderWidth);

  const canBack = historyIndex > 0;
  const canForward = historyIndex >= 0 && historyIndex < historyLength - 1;
  const externalUrl = item && (item.kind === "url" || item.kind === "file") ? item.url : undefined;
  const showExternalHint = item?.kind === "url" && isExternalNonLoopbackUrl(item.url);

  const handleSubmit = (event: FormEvent) => {
    event.preventDefault();
    const target = normalizePreviewAddress(address);
    if (!target) return;
    void openPreviewTarget(target, undefined, activeSessionId ?? undefined);
  };

  const handleOpenExternal = () => {
    if (!externalUrl) return;
    void openExternalUrl(externalUrl).catch((error) => {
      toast.error(t("preview.openError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    });
  };

  const frameWrapperClass =
    viewport === "mobile"
      ? "my-3 h-[calc(100%-1.5rem)] w-[390px] max-w-full overflow-hidden rounded-lg border border-border/70 bg-white shadow-sm"
      : viewport === "tablet"
        ? "my-3 h-[calc(100%-1.5rem)] w-[768px] max-w-full overflow-hidden rounded-lg border border-border/70 bg-white shadow-sm"
        : "h-full w-full bg-white";

  return (
    <aside
      data-testid="preview-drawer"
      style={{ width }}
      className="relative flex min-h-0 shrink-0 flex-col border-l border-border/70 bg-card/25"
      aria-label={t("preview.title")}
    >
      <PanelResizeHandle
        side="left"
        label={t("preview.resize")}
        width={width}
        testId="preview-drawer-resize"
        onResize={(next) => {
          setPreviewDrawerWide(false);
          setTaskDrawerWidth(next);
        }}
        onReset={() => {
          setPreviewDrawerWide(false);
          setTaskDrawerWidth(TASK_DRAWER_DEFAULT_WIDTH);
        }}
      />

      <div className="flex items-center gap-1.5 border-b border-border/60 px-2.5 py-1.5">
        <Globe className="size-3.5 shrink-0 text-muted-foreground/70" />
        <span
          className="min-w-0 flex-1 truncate text-[0.8125rem] font-medium text-foreground/90"
          title={item?.title ?? t("preview.title")}
        >
          {item?.title ?? t("preview.title")}
        </span>
        {item?.kind === "file" ? (
          <span className="hidden shrink-0 rounded bg-muted/60 px-1.5 py-0.5 font-mono text-xs text-muted-foreground sm:inline">
            {t("preview.localFile")}
          </span>
        ) : null}

        <div className="flex shrink-0 items-center gap-0.5 rounded-md border border-border/60 bg-background/60 p-0.5">
          {(
            [
              { id: "desktop", icon: Monitor, label: t("preview.viewport.desktop") },
              { id: "tablet", icon: Tablet, label: t("preview.viewport.tablet") },
              { id: "mobile", icon: Smartphone, label: t("preview.viewport.mobile") },
            ] as const
          ).map(({ id, icon: Icon, label }) => (
            <button
              key={id}
              type="button"
              data-testid={`preview-viewport-${id}`}
              onClick={() => setViewport(id)}
              title={label}
              aria-label={label}
              aria-pressed={viewport === id}
              className={cn(
                "flex size-6 items-center justify-center rounded transition-colors",
                viewport === id
                  ? "bg-accent text-foreground"
                  : "text-muted-foreground/70 hover:text-foreground",
              )}
            >
              <Icon className="size-3.5" />
            </button>
          ))}
        </div>

        <span className="flex shrink-0 items-center gap-0.5">
          {externalUrl ? (
            <button
              type="button"
              data-testid="preview-open-external"
              onClick={handleOpenExternal}
              title={t("preview.openExternal")}
              aria-label={t("preview.openExternal")}
              className="flex size-7 items-center justify-center rounded text-muted-foreground/70 transition-colors hover:bg-accent hover:text-foreground"
            >
              <ExternalLink className="size-3.5" />
            </button>
          ) : null}
          <button
            type="button"
            data-testid="preview-expand"
            onClick={togglePreviewDrawerWide}
            className="flex size-7 items-center justify-center rounded text-muted-foreground/70 transition-colors hover:bg-accent hover:text-foreground"
            aria-label={wide ? t("preview.collapse") : t("preview.expand")}
            title={wide ? t("preview.collapse") : t("preview.expand")}
          >
            {wide ? <Minimize2 className="size-3.5" /> : <Maximize2 className="size-3.5" />}
          </button>
          <button
            type="button"
            data-testid="preview-close"
            onClick={closePreviewDrawer}
            className="flex size-7 items-center justify-center rounded text-muted-foreground/70 transition-colors hover:bg-accent hover:text-foreground"
            aria-label={t("preview.close")}
            title={t("preview.close")}
          >
            <X className="size-3.5" />
          </button>
        </span>
      </div>

      <div className="flex items-center gap-1 border-b border-border/60 px-2 py-1.5">
        <button
          type="button"
          data-testid="preview-back"
          disabled={!canBack}
          onClick={previewBack}
          title={t("preview.back")}
          aria-label={t("preview.back")}
          className="flex size-7 shrink-0 items-center justify-center rounded text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:pointer-events-none disabled:opacity-35"
        >
          <ArrowLeft className="size-3.5" />
        </button>
        <button
          type="button"
          data-testid="preview-forward"
          disabled={!canForward}
          onClick={previewForward}
          title={t("preview.forward")}
          aria-label={t("preview.forward")}
          className="flex size-7 shrink-0 items-center justify-center rounded text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:pointer-events-none disabled:opacity-35"
        >
          <ArrowRight className="size-3.5" />
        </button>
        <button
          type="button"
          data-testid="preview-reload"
          disabled={!item}
          onClick={() => setReloadNonce((count) => count + 1)}
          title={t("preview.reload")}
          aria-label={t("preview.reload")}
          className="flex size-7 shrink-0 items-center justify-center rounded text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:pointer-events-none disabled:opacity-35"
        >
          <RotateCw className="size-3.5" />
        </button>

        <form onSubmit={handleSubmit} className="flex min-w-0 flex-1 items-center gap-1">
          <input
            type="text"
            data-testid="preview-address"
            value={address}
            onChange={(event) => setAddress(event.target.value)}
            placeholder={t("preview.addressPlaceholder")}
            aria-label={t("preview.addressPlaceholder")}
            spellCheck={false}
            className="h-7 min-w-0 flex-1 rounded-md border border-border/70 bg-background px-2 font-mono text-xs text-foreground placeholder:text-muted-foreground/55 focus:border-ring focus:outline-none"
          />
          <button
            type="submit"
            data-testid="preview-go"
            className="h-7 shrink-0 rounded-md border border-border/70 bg-background px-2 text-xs font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
          >
            {t("preview.go")}
          </button>
        </form>
      </div>

      <div className="flex min-h-0 flex-1 flex-col items-center overflow-auto bg-muted/20">
        {!item ? (
          <div className="flex flex-1 flex-col items-center justify-center px-6 text-center">
            <div className="flex size-10 items-center justify-center rounded-xl border border-border bg-card/60 text-muted-foreground">
              <Globe className="size-4" />
            </div>
            <div className="mt-3 text-[0.9375rem] font-medium text-foreground">
              {t("preview.emptyTitle")}
            </div>
            <p className="mt-1 max-w-[20rem] text-[0.8125rem] leading-relaxed text-muted-foreground">
              {t("preview.emptyHint")}
            </p>
          </div>
        ) : (
          <div className={frameWrapperClass} data-testid="preview-viewport-frame">
            {item.kind === "html" ? (
              <iframe
                key={`html-${reloadNonce}-${item.title}`}
                data-testid="preview-iframe"
                title={item.title}
                sandbox={HTML_PREVIEW_SANDBOX}
                referrerPolicy="no-referrer"
                srcDoc={htmlSrcDoc(item.html ?? "")}
                className="h-full w-full border-0 bg-white"
              />
            ) : item.kind === "file" ? (
              <iframe
                key={`file-${item.url ?? ""}-${reloadNonce}`}
                data-testid="preview-iframe"
                title={item.title}
                sandbox="allow-scripts allow-forms allow-modals allow-popups allow-same-origin"
                referrerPolicy="no-referrer"
                src={item.url}
                className="h-full w-full border-0 bg-white"
              />
            ) : (
              <iframe
                key={`url-${item.url ?? ""}-${reloadNonce}`}
                data-testid="preview-iframe"
                title={item.title}
                sandbox="allow-scripts allow-forms allow-popups allow-same-origin"
                referrerPolicy="no-referrer"
                src={item.url}
                className="h-full w-full border-0 bg-white"
              />
            )}
          </div>
        )}
      </div>

      {showExternalHint ? (
        <div className="border-t border-border/60 bg-background/60 px-3 py-1.5 text-xs text-muted-foreground">
          {t("preview.externalBlockedHint")}
        </div>
      ) : null}
    </aside>
  );
}

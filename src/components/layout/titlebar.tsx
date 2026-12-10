import { getCurrentWindow } from "@tauri-apps/api/window";
import { Copy, Minus, Square, X } from "lucide-react";
import { useEffect, useState } from "react";
import { LogoMark } from "@/components/brand/logo";
import { isTauri } from "@/lib/api";
import { useT } from "@/lib/i18n";
import { TITLEBAR_HEIGHT_CLASS } from "@/lib/layout";
import { clampSidebarWidth } from "@/lib/panel-widths";
import { useApp } from "@/lib/store";
import { cn } from "@/lib/utils";

/**
 * The window frame of a frameless desktop app.
 *
 * `decorations: false` in `tauri.conf.json` removes the Windows title strip, so
 * this 36 px bar carries the three things the OS used to: the drag region
 * (Tauri's own `data-tauri-drag-region` also turns a double click into
 * maximise/restore), the brand at the sidebar's width, and the window controls.
 */
export function TitleBar() {
  // The brand block sits exactly above the sidebar: a resized sidebar would
  // otherwise leave a seam between the drag strip and the panel below it.
  const sidebarWidth = useApp((state) => state.sidebarWidth);
  const viewportWidth = useApp((state) => state.viewportWidth);

  return (
    <header
      data-tauri-drag-region="deep"
      className={cn(
        "flex shrink-0 items-stretch border-b border-border/70 bg-background select-none",
        TITLEBAR_HEIGHT_CLASS,
      )}
    >
      <div
        data-tauri-drag-region="deep"
        data-testid="titlebar-brand"
        style={{ width: clampSidebarWidth(sidebarWidth, viewportWidth) }}
        className="flex shrink-0 items-center gap-2 border-r border-sidebar-border bg-sidebar px-3"
      >
        <LogoMark className="size-[18px] rounded-[5px]" />
        <span className="min-w-0 truncate text-[0.8125rem] font-semibold tracking-[-0.01em] text-foreground">
          G Harness
        </span>
      </div>
      <div
        data-tauri-drag-region="deep"
        className="flex min-w-0 flex-1 items-stretch justify-end"
      >
        <WindowControls />
      </div>
    </header>
  );
}

function WindowControls() {
  const { t } = useT();
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    if (!isTauri) return;
    const window = getCurrentWindow();
    let disposed = false;
    const sync = () => {
      void window
        .isMaximized()
        .then((value) => {
          if (!disposed) setMaximized(value);
        })
        .catch(() => {
          // The window is gone (closing): the button state no longer matters.
        });
    };
    sync();
    let unlisten: (() => void) | undefined;
    void window
      .onResized(sync)
      .then((dispose) => {
        if (disposed) dispose();
        else unlisten = dispose;
      })
      .catch(() => {
        // Resize notifications are an optimisation for the icon, not a gate.
      });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  // A browser tab has no native window: rendering dead buttons there would
  // promise controls that cannot work.
  if (!isTauri) return null;

  const window = getCurrentWindow();
  const control =
    "flex w-11 items-center justify-center text-muted-foreground transition-colors hover:bg-accent hover:text-foreground";

  return (
    <div className="flex items-stretch">
      <button
        type="button"
        className={control}
        onClick={() => void window.minimize()}
        aria-label={t("titlebar.minimizeWindow")}
        title={t("titlebar.minimize")}
      >
        <Minus className="size-3.5" />
      </button>
      <button
        type="button"
        className={control}
        onClick={() => {
          // `onResized` above updates the icon once the OS applied the change.
          void window.toggleMaximize();
        }}
        aria-label={maximized ? t("titlebar.restoreWindow") : t("titlebar.maximizeWindow")}
        title={maximized ? t("titlebar.restore") : t("titlebar.maximize")}
      >
        {maximized ? <Copy className="size-3" /> : <Square className="size-3" />}
      </button>
      <button
        type="button"
        className="flex w-11 items-center justify-center text-muted-foreground transition-colors hover:bg-destructive hover:text-destructive-foreground"
        onClick={() => void window.close()}
        aria-label={t("titlebar.closeWindow")}
        title={t("titlebar.close")}
      >
        <X className="size-3.5" />
      </button>
    </div>
  );
}

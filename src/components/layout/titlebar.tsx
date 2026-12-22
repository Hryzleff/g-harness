import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  ChevronRight,
  Copy,
  Download,
  Folder,
  Globe,
  Minus,
  Search,
  Square,
  Target,
  X,
} from "lucide-react";
import { useEffect, useState } from "react";
import { LogoMark } from "@/components/brand/logo";
import { ThemeToggle } from "@/components/theme-toggle";
import { Button } from "@/components/ui/button";
import { Kbd } from "@/components/ui/input";
import { Tooltip } from "@/components/ui/tooltip";
import { isTauri } from "@/lib/api";
import { useT } from "@/lib/i18n";
import { TITLEBAR_HEIGHT_CLASS } from "@/lib/layout";
import { clampSidebarWidth } from "@/lib/panel-widths";
import { useApp } from "@/lib/store";
import { cn } from "@/lib/utils";

/** Detects Apple desktop platforms so the chrome adapts to native macOS traffic lights. */
export function isMacPlatform(platform?: string): boolean {
  const source =
    platform ?? (typeof navigator !== "undefined" ? `${navigator.platform} ${navigator.userAgent}` : "");
  return /Mac|iPhone|iPad/i.test(source);
}

/**
 * Single unified 40px window header combining OS chrome and workspace navigation:
 * - macOS: native `titleBarStyle: "Overlay"` traffic lights live in the left
 *   safe inset (`pl-[5rem]`) of the sidebar header; no Windows controls are rendered.
 * - Windows / Linux: frameless window (`decorations: false`) with custom right-side
 *   minimize / maximize / close controls and `data-tauri-drag-region="deep"`.
 */
export function TitleBar({ platformOverride }: { platformOverride?: string } = {}) {
  const { t } = useT();
  const isMac = isMacPlatform(platformOverride);
  const mod = isMac ? "⌘" : "Ctrl";

  const sidebarWidth = useApp((state) => state.sidebarWidth);
  const viewportWidth = useApp((state) => state.viewportWidth);
  const sessions = useApp((state) => state.sessions);
  const activeSessionId = useApp((state) => state.activeSessionId);
  const activeProjectId = useApp((state) => state.activeProjectId);
  const projectSettingsId = useApp((state) => state.projectSettingsId);
  const projects = useApp((state) => state.projects);
  const openCommandPalette = useApp((state) => state.openCommandPalette);
  const openExportChat = useApp((state) => state.openExportChat);
  const previewDrawerOpen = useApp((state) => state.previewDrawerOpen);
  const openPreviewDrawer = useApp((state) => state.openPreviewDrawer);
  const closePreviewDrawer = useApp((state) => state.closePreviewDrawer);
  const openProjectSettings = useApp((state) => state.openProjectSettings);
  const closeProjectSettings = useApp((state) => state.closeProjectSettings);
  const selectProject = useApp((state) => state.selectProject);
  const setDraft = useApp((state) => state.setDraft);
  const setGoal = useApp((state) => state.setGoal);

  const session = sessions.find((item) => item.id === activeSessionId);
  const project = projects.find((item) => item.id === activeProjectId);

  const handleProjectClick = () => {
    if (projectSettingsId) {
      closeProjectSettings();
      return;
    }
    if (project) {
      void openProjectSettings(project.id);
    } else {
      void selectProject(null);
    }
  };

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
        className={cn(
          "flex shrink-0 items-center gap-2 border-r border-sidebar-border bg-sidebar",
          isMac ? "pl-[5rem] pr-3" : "px-3",
        )}
      >
        <LogoMark className="size-[18px] shrink-0 rounded-[5px]" />
        <span className="min-w-0 truncate text-[0.8125rem] font-semibold tracking-[-0.01em] text-foreground">
          G Harness
        </span>
      </div>

      <div
        data-tauri-drag-region="deep"
        className="flex min-w-0 flex-1 items-stretch bg-background"
      >
        <div className="flex min-w-0 items-center gap-1.5 pl-4 text-sm">
          <button
            type="button"
            onClick={handleProjectClick}
            className="flex min-w-0 max-w-[12rem] items-center gap-1.5 rounded-md px-1.5 py-1 text-muted-foreground/80 transition-colors hover:bg-accent hover:text-foreground"
          >
            <Folder className="size-3.5 shrink-0" />
            <span className="truncate">{project?.name ?? t("common.outsideProjects")}</span>
          </button>
          <ChevronRight className="size-3.5 shrink-0 text-muted-foreground/35" />
          <span className="max-w-[18rem] truncate font-medium text-foreground/90">
            {projectSettingsId
              ? t("topbar.projectSettings")
              : (session?.title ?? t("common.newChat"))}
          </span>
          {!projectSettingsId && session?.goal ? (
            <Tooltip content={t("topbar.goalTooltip")}>
              <div className="ml-1.5 flex h-6 max-w-[18rem] items-center gap-1.5 rounded-md border border-border bg-muted/45 pl-2 pr-1 text-xs text-foreground/85">
                <Target className="size-3 shrink-0 text-muted-foreground" />
                <button
                  type="button"
                  onClick={() => setDraft(`/goal ${session.goal}`)}
                  className="min-w-0 truncate text-left transition-colors hover:text-foreground"
                >
                  {session.goal}
                </button>
                <button
                  type="button"
                  onClick={() => void setGoal(null)}
                  className="flex size-4 shrink-0 items-center justify-center rounded text-muted-foreground/70 transition-colors hover:bg-accent hover:text-foreground"
                  aria-label={t("topbar.clearGoal")}
                >
                  <X className="size-3" />
                </button>
              </div>
            </Tooltip>
          ) : null}
        </div>

        {/* Dedicated drag spacer between breadcrumb and right-hand utilities. */}
        <div data-tauri-drag-region="deep" className="min-w-6 flex-1" />

        <div className={cn("flex shrink-0 items-center gap-1", isMac ? "pr-3" : "pr-2")}>
          <Tooltip content={t("palette.topbarSearchTooltip")}>
            <button
              type="button"
              onClick={openCommandPalette}
              aria-label={t("palette.topbarSearchTooltip")}
              className="flex h-7 items-center gap-2 rounded-md border border-border/70 bg-card/50 px-2 text-xs text-muted-foreground transition-colors hover:border-border hover:bg-accent/60 hover:text-foreground"
            >
              <Search className="size-3.5 shrink-0" />
              <Kbd className="border-0 bg-transparent px-0 font-mono text-xs opacity-75">
                {mod} K
              </Kbd>
            </button>
          </Tooltip>
          {!projectSettingsId && session ? (
            <Tooltip content={t("chat.export.topbarTooltip")}>
              <Button
                variant="ghost"
                size="icon-sm"
                onClick={() => openExportChat(session.id)}
                aria-label={t("chat.export.topbarTooltip")}
              >
                <Download className="size-3.5" />
              </Button>
            </Tooltip>
          ) : null}
          <Tooltip content={t("preview.toggleTooltip")}>
            <Button
              variant="ghost"
              size="icon-sm"
              data-testid="titlebar-preview-toggle"
              onClick={previewDrawerOpen ? closePreviewDrawer : openPreviewDrawer}
              aria-label={t("preview.toggleTooltip")}
              aria-pressed={previewDrawerOpen}
              className={cn(previewDrawerOpen && "bg-accent text-foreground")}
            >
              <Globe className="size-3.5" />
            </Button>
          </Tooltip>
          <ThemeToggle />
        </div>

        {!isMac ? <WindowControls /> : null}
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
      <div className="my-2 w-px bg-border/60" />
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

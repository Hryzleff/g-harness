import { AlertTriangle, RefreshCw } from "lucide-react";
import { useEffect, useRef } from "react";
import { Toaster } from "sonner";
import { LogoMark } from "@/components/brand/logo";
import { ChatWorkspace } from "@/components/chat/chat-workspace";
import { ExportChatModal } from "@/components/chat/export-chat-modal";
import { CommandPalette } from "@/components/layout/command-palette";
import { ContextMenuHost } from "@/components/layout/context-menu-host";
import { isMacPlatform, TitleBar } from "@/components/layout/titlebar";
import { McpPanel } from "@/components/panels/mcp-panel";
import { SettingsPanel } from "@/components/panels/settings-panel";
import { TemplatesPanel } from "@/components/panels/templates-panel";
import { Sidebar } from "@/components/sidebar/sidebar";
import { Button } from "@/components/ui/button";
import { TooltipProvider } from "@/components/ui/tooltip";
import { isTauri } from "@/lib/api";
import { useT } from "@/lib/i18n";
import { useApp } from "@/lib/store";
import { stepUiScale, UI_SCALE_STEP } from "@/lib/types";

export default function App() {
  const { t } = useT();
  const ready = useApp((state) => state.ready);
  const bootError = useApp((state) => state.bootError);
  const theme = useApp((state) => state.theme);
  const uiScale = useApp((state) => state.uiScale);
  const init = useApp((state) => state.init);
  const newChat = useApp((state) => state.newChat);
  const openPanel = useApp((state) => state.openPanel);
  const closePanel = useApp((state) => state.closePanel);
  const toggleCommandPalette = useApp((state) => state.toggleCommandPalette);
  const closeCommandPalette = useApp((state) => state.closeCommandPalette);
  const closeExportChat = useApp((state) => state.closeExportChat);
  const setUiScale = useApp((state) => state.setUiScale);
  const setViewportWidth = useApp((state) => state.setViewportWidth);
  const checkAppUpdate = useApp((state) => state.checkAppUpdate);
  // Hotkey presses can arrive faster than the backend commits, so the target
  // lives in a ref that is advanced synchronously before the async write.
  const scaleTarget = useRef(uiScale);
  const scaleWrites = useRef(0);

  useEffect(() => {
    void init();
  }, [init]);

  // Silent background check shortly after launch and every 4 hours so a new
  // signed release surfaces an inline "Update" button without interrupting work.
  useEffect(() => {
    if (!ready || !isTauri) return;
    const initial = window.setTimeout(() => {
      void checkAppUpdate({ silent: true });
    }, 5_000);
    const periodic = window.setInterval(
      () => {
        void checkAppUpdate({ silent: true });
      },
      4 * 60 * 60 * 1000,
    );
    return () => {
      window.clearTimeout(initial);
      window.clearInterval(periodic);
    };
  }, [ready, checkAppUpdate]);

  // Both side panels are clamped against the window: a resize has to reach the
  // store, or a wide drawer left over from a big window would squeeze the chat
  // below its 360 px floor.
  useEffect(() => {
    const sync = () => setViewportWidth(window.innerWidth);
    sync();
    window.addEventListener("resize", sync);
    return () => window.removeEventListener("resize", sync);
  }, [setViewportWidth]);

  useEffect(() => {
    /**
     * Edge WebView2 ships its own browser menu ("Reload", "Inspect", "Save as"),
     * which has no place in a desktop app. Every right-click is suppressed here;
     * fields that need the system cut/copy/paste keep it, and the composer
     * opts out with `data-custom-context-menu` to show the app menu instead.
     */
    const handler = (event: MouseEvent) => {
      const target = event.target as HTMLElement | null;
      const field = target?.closest<HTMLElement>("input, textarea, [contenteditable='true']");
      if (field && !field.hasAttribute("data-custom-context-menu")) return;
      event.preventDefault();
    };
    document.addEventListener("contextmenu", handler);
    return () => document.removeEventListener("contextmenu", handler);
  }, []);

  useEffect(() => {
    // While a hotkey write is in flight its target is newer than committed
    // state, so only adopt state values once every write has settled.
    if (scaleWrites.current === 0) scaleTarget.current = uiScale;
    document.documentElement.style.setProperty("--ui-scale", String(uiScale));
  }, [uiScale]);

  useEffect(() => {
    const settleScale = () => {
      scaleWrites.current -= 1;
      if (scaleWrites.current === 0) {
        // A refused write keeps the previous scale; re-sync the ref either way.
        scaleTarget.current = useApp.getState().uiScale;
      }
    };
    const applyScale = (next: number) => {
      scaleTarget.current = next;
      scaleWrites.current += 1;
      void setUiScale(next).then(settleScale, settleScale);
    };

    const handler = (event: KeyboardEvent) => {
      const mod = event.metaKey || event.ctrlKey;
      if (mod && event.key.toLowerCase() === "k") {
        event.preventDefault();
        toggleCommandPalette();
        return;
      }
      if (mod && event.key.toLowerCase() === "n") {
        event.preventDefault();
        closeCommandPalette();
        closeExportChat();
        closePanel();
        newChat();
        return;
      }
      if (mod && event.key === ",") {
        event.preventDefault();
        openPanel("settings");
        return;
      }
      // Platform-native zoom: Cmd on macOS, Ctrl on Windows/Linux.
      const zoomMod = isMacPlatform()
        ? event.metaKey && !event.ctrlKey
        : event.ctrlKey && !event.metaKey;
      if (zoomMod && !event.altKey) {
        if (event.key === "=" || event.key === "+") {
          event.preventDefault();
          const current = scaleTarget.current;
          const next = stepUiScale(current, UI_SCALE_STEP);
          if (next !== current) applyScale(next);
          return;
        }
        if (event.key === "-") {
          event.preventDefault();
          const current = scaleTarget.current;
          const next = stepUiScale(current, -UI_SCALE_STEP);
          if (next !== current) applyScale(next);
          return;
        }
        if (event.key === "0") {
          event.preventDefault();
          if (scaleTarget.current !== 1) applyScale(1);
          return;
        }
      }
      if (event.key === "Escape") {
        if (event.defaultPrevented) return;
        const current = useApp.getState();
        if (current.commandPaletteOpen) {
          closeCommandPalette();
        } else if (current.exportChatSessionId) {
          closeExportChat();
        } else {
          closePanel();
        }
      }
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, [newChat, openPanel, closePanel, toggleCommandPalette, closeCommandPalette, closeExportChat, setUiScale]);

  if (bootError) {
    return (
      <div className="flex h-full flex-col items-center justify-center gap-4 bg-background px-8">
        <div className="flex size-10 items-center justify-center rounded-xl border border-destructive/25 bg-destructive/10 text-destructive">
          <AlertTriangle className="size-5" />
        </div>
        <div className="max-w-[26.25rem] text-center">
          <div className="text-sm font-medium text-foreground">{t("app.bootErrorTitle")}</div>
          <p className="mt-1.5 text-[0.8125rem] leading-relaxed text-muted-foreground">{bootError}</p>
        </div>
        <Button variant="outline" size="sm" onClick={() => window.location.reload()}>
          <RefreshCw className="size-3.5" />
          {t("app.restart")}
        </Button>
      </div>
    );
  }

  if (!ready) {
    return (
      <div className="flex h-full flex-col items-center justify-center gap-4 bg-background">
        <LogoMark className="size-11 rounded-xl" />
        <div className="text-center">
          <div className="text-sm font-medium text-foreground">G Harness</div>
          <div className="mt-1 text-[0.8125rem] text-muted-foreground">
            {t("app.loadingWorkspace")}
          </div>
        </div>
        <div className="h-0.5 w-36 overflow-hidden rounded-full bg-muted">
          <div className="h-full w-1/2 animate-pulse rounded-full bg-primary/70" />
        </div>
      </div>
    );
  }

  return (
    <TooltipProvider delayDuration={250}>
      <div className="flex h-full w-full flex-col overflow-hidden bg-background">
        <TitleBar />
        <div className="flex min-h-0 flex-1 overflow-hidden">
          <Sidebar />
          <ChatWorkspace />
        </div>
      </div>
      <ContextMenuHost />
      <CommandPalette />
      <ExportChatModal />
      <McpPanel />
      <TemplatesPanel />
      <SettingsPanel />
      <Toaster
        theme={theme}
        position="bottom-right"
        gap={8}
        toastOptions={{
          classNames: {
            toast:
              "!bg-popover !border !border-border !text-popover-foreground !shadow-xl !rounded-lg",
            title: "!text-sm !font-medium",
            description: "!text-[0.8125rem] !text-muted-foreground",
            actionButton: "!bg-primary !text-primary-foreground",
          },
        }}
      />
    </TooltipProvider>
  );
}

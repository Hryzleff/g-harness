import { ChevronRight, Download, Folder, Search, Target, X } from "lucide-react";
import { ThemeToggle } from "@/components/theme-toggle";
import { Button } from "@/components/ui/button";
import { Kbd } from "@/components/ui/input";
import { Tooltip } from "@/components/ui/tooltip";
import { useT } from "@/lib/i18n";
import { useApp } from "@/lib/store";

const isMac = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform);
const mod = isMac ? "⌘" : "Ctrl";

export function Topbar() {
  const { t } = useT();
  const sessions = useApp((state) => state.sessions);
  const activeSessionId = useApp((state) => state.activeSessionId);
  const activeProjectId = useApp((state) => state.activeProjectId);
  const projectSettingsId = useApp((state) => state.projectSettingsId);
  const projects = useApp((state) => state.projects);
  const openCommandPalette = useApp((state) => state.openCommandPalette);
  const openExportChat = useApp((state) => state.openExportChat);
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
      data-tauri-drag-region
      className="flex h-11 shrink-0 items-center justify-between gap-4 border-b border-border/60 bg-background px-4"
    >
      <div className="flex min-w-0 items-center gap-1.5 text-sm" data-tauri-drag-region>
        <button
          type="button"
          onClick={handleProjectClick}
          className="flex min-w-0 items-center gap-1.5 rounded-md px-1.5 py-1 text-muted-foreground/80 transition-colors hover:bg-accent hover:text-foreground"
        >
          <Folder className="size-3.5 shrink-0" />
          <span className="truncate">{project?.name ?? t("common.outsideProjects")}</span>
        </button>
        <ChevronRight className="size-3.5 shrink-0 text-muted-foreground/35" />
        <span className="truncate font-medium text-foreground/90">
          {projectSettingsId
            ? t("topbar.projectSettings")
            : (session?.title ?? t("common.newChat"))}
        </span>
        {!projectSettingsId && session?.goal ? (
          <Tooltip content={t("topbar.goalTooltip")}>
            <div className="ml-1.5 flex h-6 max-w-[20rem] items-center gap-1.5 rounded-md border border-border bg-muted/45 pl-2 pr-1 text-xs text-foreground/85">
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

      <div className="flex shrink-0 items-center gap-1">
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
        <ThemeToggle />
      </div>
    </header>
  );
}

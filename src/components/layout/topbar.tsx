import { ChevronRight, Cpu, Download, Folder, Plug, Search, Settings, Target, X } from "lucide-react";
import { Badge } from "@/components/reui/badge";
import { ThemeToggle } from "@/components/theme-toggle";
import { Button } from "@/components/ui/button";
import { Tooltip } from "@/components/ui/tooltip";
import { useT } from "@/lib/i18n";
import { protocolShort } from "@/lib/protocols";
import { useApp } from "@/lib/store";
import { cn } from "@/lib/utils";

export function Topbar() {
  const { t } = useT();
  const sessions = useApp((state) => state.sessions);
  const activeSessionId = useApp((state) => state.activeSessionId);
  const activeProjectId = useApp((state) => state.activeProjectId);
  const projectSettingsId = useApp((state) => state.projectSettingsId);
  const projects = useApp((state) => state.projects);
  const servers = useApp((state) => state.servers);
  const sessionMcp = useApp((state) => state.sessionMcp);
  const pi = useApp((state) => state.pi);
  const modelConnections = useApp((state) => state.modelConnections);
  const activeModelId = useApp((state) => state.activeModelId);
  const activeConnectionId = useApp((state) => state.activeConnectionId);
  const openPanel = useApp((state) => state.openPanel);
  const openCommandPalette = useApp((state) => state.openCommandPalette);
  const openExportChat = useApp((state) => state.openExportChat);
  const openProjectSettings = useApp((state) => state.openProjectSettings);
  const selectProject = useApp((state) => state.selectProject);
  const setDraft = useApp((state) => state.setDraft);
  const setGoal = useApp((state) => state.setGoal);

  const session = sessions.find((item) => item.id === activeSessionId);
  const project = projects.find((item) => item.id === activeProjectId);
  const activeMcp = servers.filter((server) => server.enabled && sessionMcp.includes(server.id));
  const connection =
    modelConnections.find(
      (item) => item.id === (session?.connectionId ?? activeConnectionId),
    ) ?? modelConnections[0];
  const rpc = pi?.mode === "rpc";

  return (
    <header
      data-tauri-drag-region
      className="flex h-12 shrink-0 items-center justify-between gap-4 border-b border-border/60 bg-background/70 px-4 backdrop-blur"
    >
      <div className="flex min-w-0 items-center gap-1.5 text-sm" data-tauri-drag-region>
        <button
          type="button"
          onClick={() => (project ? void openProjectSettings(project.id) : void selectProject(null))}
          className="flex min-w-0 items-center gap-1.5 rounded px-1 py-0.5 text-muted-foreground/70 transition-colors hover:bg-accent hover:text-foreground"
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
            <div className="ml-1 flex h-6 max-w-[21.25rem] items-center gap-1 rounded-full border border-primary/25 bg-primary/10 pl-1.5 pr-0.5 text-xs text-primary/90">
              <Target className="size-3.5 shrink-0" />
              <button
                type="button"
                onClick={() => setDraft(`/goal ${session.goal}`)}
                className="min-w-0 truncate text-left transition-colors hover:text-primary"
              >
                {session.goal}
              </button>
              <button
                type="button"
                onClick={() => void setGoal(null)}
                className="flex size-5 shrink-0 items-center justify-center rounded-full text-primary/60 transition-colors hover:bg-primary/15 hover:text-primary"
                aria-label={t("topbar.clearGoal")}
              >
                <X className="size-4" />
              </button>
            </div>
          </Tooltip>
        ) : null}
        {!projectSettingsId && activeMcp.length > 0 ? (
          <Badge variant="outline" size="xs" className="ml-1 hidden gap-1 font-mono md:inline-flex">
            <Plug className="size-3.5" />
            {activeMcp.map((server) => server.shortName).join(" · ")}
          </Badge>
        ) : null}
        {!projectSettingsId && connection ? (
          <Tooltip
            content={`${connection.provider} · ${connection.protocol} · ${connection.baseUrl}`}
          >
            <Badge variant="outline" size="xs" className="ml-1 hidden gap-1 md:inline-flex">
              <Cpu className="size-3.5" />
              <span className="max-w-[8.75rem] truncate">{connection.name}</span>
              <span className="font-mono text-muted-foreground/60">
                {session?.modelId ?? activeModelId}
              </span>
              <span className="rounded border border-border/60 px-1 font-mono text-xs text-muted-foreground/70">
                {protocolShort(connection.protocol)}
              </span>
            </Badge>
          </Tooltip>
        ) : null}
      </div>

      <div className="flex shrink-0 items-center gap-1.5">
        <Tooltip content={pi?.detail ?? t("topbar.engineUnknown")}>
          <div
            className={cn(
              "flex h-6 items-center gap-1.5 rounded-full border px-2 font-mono text-xs",
              rpc
                ? "border-success/25 bg-success/10 text-success"
                : "border-warning/25 bg-warning/10 text-warning",
            )}
          >
            <span
              className={cn(
                "size-1.5 rounded-full",
                rpc ? "bg-success" : "bg-warning animate-pulse-dot",
              )}
            />
            {rpc ? t("topbar.engineReady") : t("topbar.engineUnavailable")}
          </div>
        </Tooltip>

        <Tooltip
          content={project?.folders[0] ?? t("topbar.noWorkspaceFolder")}
        >
          <div className="hidden h-6 max-w-[17.5rem] items-center gap-1.5 rounded-full border border-border bg-card/40 px-2 font-mono text-xs text-muted-foreground lg:flex">
            <Folder className="size-3.5 shrink-0 text-muted-foreground/70" />
            <span className="truncate">{project?.folders[0] ?? "—"}</span>
          </div>
        </Tooltip>

        <div className="mx-0.5 h-4 w-px bg-border" />
        <Tooltip content={t("palette.topbarSearchTooltip")}>
          <Button
            variant="ghost"
            size="icon-sm"
            onClick={openCommandPalette}
            aria-label={t("palette.topbarSearchTooltip")}
          >
            <Search className="size-4" />
          </Button>
        </Tooltip>
        {!projectSettingsId && session ? (
          <Tooltip content={t("chat.export.topbarTooltip")}>
            <Button
              variant="ghost"
              size="icon-sm"
              onClick={() => openExportChat(session.id)}
              aria-label={t("chat.export.topbarTooltip")}
            >
              <Download className="size-4" />
            </Button>
          </Tooltip>
        ) : null}
        <ThemeToggle />
        <Tooltip content={t("topbar.settingsAndSecurity")}>
          <Button
            variant="ghost"
            size="icon-sm"
            onClick={() => openPanel("settings")}
            aria-label={t("topbar.settingsAndSecurity")}
          >
            <Settings className="size-4" />
          </Button>
        </Tooltip>
      </div>
    </header>
  );
}

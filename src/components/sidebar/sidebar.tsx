import {
  Check,
  ChevronDown,
  ChevronRight,
  Folder,
  FolderInput,
  Globe,
  LogOut,
  MoreHorizontal,
  Pin,
  PinOff,
  Plus,
  Plug,
  Search,
  Settings,
  Settings2,
  SlidersHorizontal,
  Trash2,
  X,
} from "lucide-react";
import { useMemo, useState, useEffect, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Kbd } from "@/components/ui/input";
import { ConfirmActions } from "@/components/ui/inline-confirm";
import { openContextMenu } from "@/lib/context-menu";
import { useT } from "@/lib/i18n";
import { clampSidebarWidth, SIDEBAR_DEFAULT_WIDTH } from "@/lib/panel-widths";
import { PanelResizeHandle } from "@/components/layout/resize-handle";
import type { SessionStatus } from "@/lib/session-runs";
import { useApp } from "@/lib/store";
import type { McpServer, Project, Session } from "@/lib/types";
import { cn, initials, relativeTime } from "@/lib/utils";

const isMac = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform);
const mod = isMac ? "⌘" : "Ctrl";

export function Sidebar() {
  const { t, locale } = useT();
  const sessions = useApp((state) => state.sessions);
  const servers = useApp((state) => state.servers);
  const projects = useApp((state) => state.projects);
  const activeProjectId = useApp((state) => state.activeProjectId);
  const activeSessionId = useApp((state) => state.activeSessionId);
  const search = useApp((state) => state.search);
  const filterMcp = useApp((state) => state.filterMcp);
  const projectsExpanded = useApp((state) => state.projectsExpanded);
  const userName = useApp((state) => state.userName);
  const userRole = useApp((state) => state.userRole);
  const setSearch = useApp((state) => state.setSearch);
  const setFilterMcp = useApp((state) => state.setFilterMcp);
  const selectSession = useApp((state) => state.selectSession);
  const selectProject = useApp((state) => state.selectProject);
  const openProjectSettings = useApp((state) => state.openProjectSettings);
  const toggleProjectsExpanded = useApp((state) => state.toggleProjectsExpanded);
  const createProject = useApp((state) => state.createProject);
  const newChat = useApp((state) => state.newChat);
  const newStandaloneChat = useApp((state) => state.newStandaloneChat);
  const newChatInProject = useApp((state) => state.newChatInProject);
  const togglePin = useApp((state) => state.togglePin);
  const removeSession = useApp((state) => state.removeSession);
  const moveSession = useApp((state) => state.moveSession);
  const openPanel = useApp((state) => state.openPanel);
  const toggleTheme = useApp((state) => state.toggleTheme);
  const setUiLocale = useApp((state) => state.setUiLocale);
  const sidebarWidth = useApp((state) => state.sidebarWidth);
  const viewportWidth = useApp((state) => state.viewportWidth);
  const setSidebarWidth = useApp((state) => state.setSidebarWidth);
  // The stored width is the user's preference; the viewport caps what is drawn.
  const width = clampSidebarWidth(sidebarWidth, viewportWidth);

  const [projectFormOpen, setProjectFormOpen] = useState(false);
  const [projectName, setProjectName] = useState("");
  const activeServers = servers.filter((server) => server.enabled);

  const filtered = useMemo(() => {
    const query = search.trim().toLowerCase();
    return sessions.filter((session) => {
      const matchesQuery =
        !query ||
        session.title.toLowerCase().includes(query) ||
        session.preview.toLowerCase().includes(query);
      const matchesMcp = !filterMcp || session.mcpIds.includes(filterMcp);
      return matchesQuery && matchesMcp;
    });
  }, [sessions, search, filterMcp]);

  const projectSessions = activeProjectId
    ? filtered.filter((session) => session.projectId === activeProjectId)
    : [];
  const pinned = projectSessions.filter((session) => session.pinned);
  const recent = projectSessions.filter((session) => !session.pinned);
  const conversations = filtered.filter((session) => !session.projectId);
  const visibleProjects = projectsExpanded ? projects : projects.slice(0, 5);
  const countFor = (project: Project) =>
    sessions.filter((session) => session.projectId === project.id).length;

  const submitProject = () => {
    const name = projectName.trim();
    if (!name) return;
    void createProject(name);
    setProjectName("");
    setProjectFormOpen(false);
  };

  return (
    <aside
      data-testid="sidebar"
      style={{ width }}
      className="relative flex shrink-0 flex-col border-r border-sidebar-border bg-sidebar"
    >
      <PanelResizeHandle
        side="right"
        label={t("sidebar.resizeLabel")}
        width={width}
        testId="sidebar-resize"
        onResize={setSidebarWidth}
        onReset={() => setSidebarWidth(SIDEBAR_DEFAULT_WIDTH)}
      />
      <div className="px-3 pt-2.5">
        <div className="group relative">
          <Search className="pointer-events-none absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground/60" />
          <input
            id="chat-search"
            value={search}
            onChange={(event) => setSearch(event.target.value)}
            placeholder={t("sidebar.searchPlaceholder")}
            className="h-9 w-full rounded-md border border-sidebar-border bg-transparent pl-8 pr-14 text-sm text-foreground outline-none transition-colors placeholder:text-muted-foreground/60 focus:border-ring/60 focus:bg-background/40"
          />
          {search ? (
            <button
              type="button"
              onClick={() => setSearch("")}
              className="absolute right-8 top-1/2 flex size-5 -translate-y-1/2 items-center justify-center rounded text-muted-foreground hover:bg-accent hover:text-foreground"
            >
              <X className="size-3.5" />
            </button>
          ) : null}
          <Kbd className="pointer-events-none absolute right-2 top-1/2 -translate-y-1/2 text-xs opacity-70">
            {mod} K
          </Kbd>
        </div>
      </div>

      <div className="px-3 pb-2 pt-2">
        <Button className="w-full justify-start" onClick={newChat}>
          <Plus className="size-3.5" />
          {t("common.newChat")}
          <span className="ml-auto font-mono text-xs font-normal opacity-60">{mod} N</span>
        </Button>
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto px-2 pb-2">
        <div className="mb-1 flex items-center justify-between px-1.5 pt-1">
          <span className="text-xs font-medium uppercase tracking-[0.12em] text-muted-foreground/70">
            {t("sidebar.projects")}
          </span>
          <div className="flex items-center gap-0.5">
            <span className="font-mono text-xs text-muted-foreground/40">{projects.length}</span>
            <button
              type="button"
              onClick={() => setProjectFormOpen((value) => !value)}
              className="flex size-5 items-center justify-center rounded text-muted-foreground/60 transition-colors hover:bg-accent hover:text-foreground"
              aria-label={t("sidebar.createProjectAria")}
            >
              <Plus className="size-3.5" />
            </button>
          </div>
        </div>

        {projectFormOpen ? (
          <div className="mb-1 rounded-md border border-border/70 bg-card/40 p-1.5">
            <input
              autoFocus
              value={projectName}
              onChange={(event) => setProjectName(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Enter") submitProject();
                if (event.key === "Escape") setProjectFormOpen(false);
              }}
              placeholder={t("sidebar.projectNamePlaceholder")}
              className="h-8 w-full rounded border border-border bg-transparent px-2 text-sm outline-none focus:border-ring/60"
            />
            <div className="mt-1 flex justify-end gap-1">
              <Button size="sm" variant="ghost" className="h-8 px-2 text-sm" onClick={() => setProjectFormOpen(false)}>
                {t("common.cancel")}
              </Button>
              <Button size="sm" className="h-8 px-2 text-sm" onClick={submitProject}>
                {t("common.create")}
              </Button>
            </div>
          </div>
        ) : null}

        <div className="space-y-0.5">
          {visibleProjects.map((project) => (
            <ProjectRow
              key={project.id}
              project={project}
              active={activeProjectId === project.id}
              count={countFor(project)}
              onSelect={() => void selectProject(project.id)}
              onSettings={() => void openProjectSettings(project.id)}
              onNewChat={() => void newChatInProject(project.id)}
            />
          ))}
          {projects.length === 0 ? (
            <div className="px-2 py-3 text-center text-[0.8125rem] leading-relaxed text-muted-foreground/60">
              {t("sidebar.emptyProjects")}
            </div>
          ) : null}
          {projects.length > 5 ? (
            <button
              type="button"
              onClick={toggleProjectsExpanded}
              className="flex w-full items-center gap-1 px-2 py-1 text-xs text-muted-foreground transition-colors hover:text-foreground"
            >
              <ChevronRight className={cn("size-3.5 transition-transform", projectsExpanded && "rotate-90")} />
              {projectsExpanded
                ? t("sidebar.collapse")
                : t("sidebar.showAllProjects", { count: projects.length })}
            </button>
          ) : null}
        </div>

        {activeProjectId ? (
          <>
            {pinned.length > 0 ? (
              <SessionGroup
                label={t("sidebar.pinned")}
                count={pinned.length}
                sessions={pinned}
                activeSessionId={activeSessionId}
                projects={projects}
                onSelect={selectSession}
                onTogglePin={togglePin}
                onDelete={removeSession}
                onMove={moveSession}
              />
            ) : null}

            <div className="mb-1 mt-3 flex items-center justify-between px-1.5">
              <span className="text-xs font-medium uppercase tracking-[0.12em] text-muted-foreground/70">
                {t("sidebar.projectChats")}
              </span>
              <div className="flex items-center gap-0.5">
                {filterMcp ? (
                  <button
                    type="button"
                    onClick={() => setFilterMcp(null)}
                    className="inline-flex h-5 items-center rounded px-1 text-xs text-primary hover:underline"
                  >
                    {t("sidebar.resetFilter")}
                  </button>
                ) : null}
                <McpFilterMenu
                  servers={servers}
                  value={filterMcp}
                  onChange={setFilterMcp}
                />
              </div>
            </div>

            {recent.length > 0 ? (
              <div className="space-y-0.5">
                {recent.map((session) => (
                  <ChatRow
                    key={session.id}
                    session={session}
                    active={session.id === activeSessionId}
                    projects={projects}
                    onSelect={selectSession}
                    onTogglePin={togglePin}
                    onDelete={removeSession}
                    onMove={moveSession}
                  />
                ))}
              </div>
            ) : (
              <div className="px-2 py-5 text-center text-[0.8125rem] leading-relaxed text-muted-foreground/60">
                {projectSessions.length === 0
                  ? t("sidebar.noProjectChats")
                  : t("sidebar.nothingFound")}
              </div>
            )}
          </>
        ) : (
          <div className="mt-3 px-2 py-3 text-[0.8125rem] leading-relaxed text-muted-foreground/55">
            {t("sidebar.selectProjectHint")}
          </div>
        )}

        <div className="mb-1 mt-4 flex items-center justify-between px-1.5">
          <span className="text-xs font-medium uppercase tracking-[0.12em] text-muted-foreground/70">
            {t("common.outsideProjects")}
          </span>
          <div className="flex items-center gap-1">
            <span className="font-mono text-xs text-muted-foreground/40">
              {conversations.length}
            </span>
            <button
              type="button"
              onClick={newStandaloneChat}
              aria-label={t("sidebar.newStandaloneChat")}
              title={t("sidebar.newStandaloneChat")}
              className="flex size-5 items-center justify-center rounded text-muted-foreground/60 transition-colors hover:bg-accent hover:text-foreground"
            >
              <Plus className="size-3.5" />
            </button>
          </div>
        </div>
        {conversations.length > 0 ? (
          <div className="space-y-0.5">
            {conversations.map((session) => (
              <ChatRow
                key={session.id}
                session={session}
                active={session.id === activeSessionId}
                projects={projects}
                onSelect={selectSession}
                onTogglePin={togglePin}
                onDelete={removeSession}
                onMove={moveSession}
              />
            ))}
          </div>
        ) : (
          <div className="px-2 py-4 text-center text-[0.8125rem] leading-relaxed text-muted-foreground/55">
            {t("sidebar.outsideProjectsHint")}
          </div>
        )}
      </div>

      <div className="space-y-0.5 border-t border-sidebar-border px-2 py-2">
        <QuickAction
          icon={<Plug className="size-3.5" />}
          label={t("sidebar.mcpConnectors")}
          meta={
            <span className="flex items-center gap-1.5">
              <span
                className={cn(
                  "size-1.5 rounded-full",
                  activeServers.length > 0 ? "bg-success/80" : "bg-muted-foreground/40",
                )}
              />
              <span className="font-mono text-xs text-muted-foreground">
                {activeServers.length}/{servers.length}
              </span>
            </span>
          }
          onClick={() => openPanel("mcp")}
        />
        <QuickAction
          icon={<Settings className="size-3.5" />}
          label={t("sidebar.settings")}
          onClick={() => openPanel("settings")}
        />
      </div>

      <div className="border-t border-sidebar-border p-2">
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <button
              type="button"
              className="flex w-full items-center gap-2.5 rounded-md px-2 py-1.5 text-left transition-colors hover:bg-sidebar-accent"
            >
              <div className="flex size-8 shrink-0 items-center justify-center rounded-full bg-foreground text-xs font-semibold text-background ring-1 ring-border">
                {initials(userName) || "U"}
              </div>
              <div className="min-w-0 flex-1">
                <div className="truncate text-sm font-medium text-foreground">{userName}</div>
                <div className="truncate text-xs text-muted-foreground/75">{userRole}</div>
              </div>
              <ChevronDown className="size-3.5 shrink-0 text-muted-foreground/60" />
            </button>
          </DropdownMenuTrigger>
          <DropdownMenuContent side="right" align="end" sideOffset={8} className="w-[15rem]">
            <DropdownMenuLabel>{t("sidebar.account")}</DropdownMenuLabel>
            <div className="px-2 pb-1.5">
              <div className="text-sm font-medium text-foreground">{userName}</div>
              <div className="mt-0.5 text-xs text-muted-foreground">{userRole}</div>
            </div>
            <DropdownMenuSeparator />
            <DropdownMenuItem onSelect={() => openPanel("settings")}>
              <Settings className="size-3.5" />
              {t("topbar.settingsAndSecurity")}
            </DropdownMenuItem>
            <DropdownMenuItem onSelect={toggleTheme}>
              <span className="size-3.5 rounded-full border border-current opacity-60" />
              {t("sidebar.switchTheme")}
            </DropdownMenuItem>
            <DropdownMenuItem onSelect={() => void setUiLocale(locale === "en" ? "ru" : "en")}>
              <Globe className="size-3.5" />
              {t("sidebar.languageSwitch", {
                language: locale === "en" ? t("common.language.en") : t("common.language.ru"),
              })}
            </DropdownMenuItem>
            <DropdownMenuSeparator />
            <DropdownMenuItem disabled>
              <LogOut className="size-3.5" />
              {t("sidebar.signOut")}
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      </div>
    </aside>
  );
}

function SessionGroup({
  label,
  count,
  sessions,
  activeSessionId,
  projects,
  onSelect,
  onTogglePin,
  onDelete,
  onMove,
}: {
  label: string;
  count: number;
  sessions: Session[];
  activeSessionId: string | null;
  projects: Project[];
  onSelect: (id: string) => void;
  onTogglePin: (id: string) => void;
  onDelete: (id: string) => void;
  onMove: (id: string, projectId: string | null) => void;
}) {
  return (
    <div className="mb-1">
      <div className="flex items-center gap-1.5 px-1.5 py-1">
        <span className="text-xs font-medium uppercase tracking-[0.12em] text-muted-foreground/70">
          {label}
        </span>
        <span className="font-mono text-xs text-muted-foreground/50">{count}</span>
      </div>
      <div className="space-y-0.5">
        {sessions.map((session) => (
          <ChatRow
            key={session.id}
            session={session}
            active={session.id === activeSessionId}
            projects={projects}
            onSelect={onSelect}
            onTogglePin={onTogglePin}
            onDelete={onDelete}
            onMove={onMove}
          />
        ))}
      </div>
    </div>
  );
}

function ProjectRow({
  project,
  active,
  count,
  onSelect,
  onSettings,
  onNewChat,
}: {
  project: Project;
  active: boolean;
  count: number;
  onSelect: () => void;
  onSettings: () => void;
  onNewChat: () => void;
}) {
  const { t } = useT();
  return (
    <div
      role="button"
      tabIndex={0}
      onClick={onSelect}
      onKeyDown={(event) => {
        if (event.key === "Enter" || event.key === " ") {
          event.preventDefault();
          onSelect();
        }
      }}
      onContextMenu={(event) => {
        event.preventDefault();
        event.stopPropagation();
        openContextMenu(
          { kind: "project", projectId: project.id, projectName: project.name },
          event,
        );
      }}
      className={cn(
        "group relative flex cursor-pointer items-center gap-2 rounded-md px-2 py-1.5 text-left transition-colors",
        active ? "bg-sidebar-accent" : "hover:bg-sidebar-accent/60",
      )}
    >
      <Folder className={cn("size-3.5 shrink-0", active ? "text-primary/80" : "text-muted-foreground/60")} />
      <span
        className={cn(
          "min-w-0 flex-1 truncate text-sm",
          active ? "font-medium text-foreground" : "text-foreground/85",
        )}
      >
        {project.name}
      </span>
      <span className="font-mono text-xs text-muted-foreground/40 group-hover:hidden group-focus-within:hidden">
        {count}
      </span>
      {/* Two hover affordances only: a new chat in this project and its settings. */}
      <span className="flex items-center gap-0.5 opacity-0 transition-opacity group-hover:opacity-100 group-focus-within:opacity-100">
        <button
          type="button"
          onClick={(event) => {
            event.stopPropagation();
            onNewChat();
          }}
          className="flex size-5 items-center justify-center rounded text-muted-foreground/60 transition-colors hover:bg-accent hover:text-foreground"
          aria-label={t("sidebar.newChatInProjectAria", { name: project.name })}
          title={t("sidebar.newChatInProject")}
        >
          <Plus className="size-3.5" />
        </button>
        <button
          type="button"
          onClick={(event) => {
            event.stopPropagation();
            onSettings();
          }}
          className="flex size-5 items-center justify-center rounded text-muted-foreground/60 transition-colors hover:bg-accent hover:text-foreground"
          aria-label={t("sidebar.projectSettingsAria", { name: project.name })}
          title={t("sidebar.projectSettings")}
        >
          <Settings2 className="size-3.5" />
        </button>
      </span>
    </div>
  );
}

function ChatRow({
  session,
  active,
  projects,
  onSelect,
  onTogglePin,
  onDelete,
  onMove,
}: {
  session: Session;
  active: boolean;
  projects: Project[];
  onSelect: (id: string) => void;
  onTogglePin: (id: string) => void;
  onDelete: (id: string) => void;
  onMove: (id: string, projectId: string | null) => void;
}) {
  const { t, locale } = useT();
  const [confirming, setConfirming] = useState(false);
  // The row mirrors this session's own run, so two chats streaming at once are
  // both visible without opening either of them.
  const status = useApp((state) => state.sessionStatus(session.id));
  useEffect(() => {
    if (!confirming) return;
    const timer = window.setTimeout(() => setConfirming(false), 4000);
    return () => window.clearTimeout(timer);
  }, [confirming]);

  return (
    <div
      role="button"
      tabIndex={0}
      onClick={() => onSelect(session.id)}
      onKeyDown={(event) => {
        if (event.key === "Enter" || event.key === " ") {
          event.preventDefault();
          onSelect(session.id);
        }
      }}
      onContextMenu={(event) => {
        event.preventDefault();
        event.stopPropagation();
        openContextMenu(
          {
            kind: "chat",
            sessionId: session.id,
            sessionTitle: session.title,
            pinned: session.pinned,
            projectId: session.projectId,
          },
          event,
        );
      }}
      className={cn(
        "group relative cursor-pointer rounded-md px-2 py-1.5 text-left transition-colors",
        active ? "bg-sidebar-accent" : "hover:bg-sidebar-accent/60",
      )}
    >
      <div className="flex items-center gap-1.5 pr-6">
        {session.pinned ? <Pin className="size-3.5 shrink-0 text-primary/70" /> : null}
        <span
          className={cn(
            "min-w-0 truncate text-sm leading-5",
            active ? "font-medium text-foreground" : "text-foreground/90",
          )}
        >
          {session.title}
        </span>
        <SessionActivity status={status} />
      </div>
      <div className="mt-0.5 flex items-center gap-1 text-[0.8125rem] text-muted-foreground/65">
        <span className="shrink-0">{relativeTime(session.updatedAt, locale)}</span>
        <span className="text-border">·</span>
        <span className="truncate">{session.preview || t("sidebar.noMessages")}</span>
      </div>

      <div className="absolute right-1 top-1.5 opacity-0 transition-opacity group-hover:opacity-100 group-focus-within:opacity-100">
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <button
              type="button"
              onClick={(event) => event.stopPropagation()}
              className="flex size-5 items-center justify-center rounded bg-sidebar-accent/90 text-muted-foreground hover:text-foreground"
              aria-label={t("sidebar.chatActionsAria")}
            >
              <MoreHorizontal className="size-3.5" />
            </button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end" className="w-[13rem]">
            <DropdownMenuItem onSelect={() => onTogglePin(session.id)}>
              {session.pinned ? <PinOff className="size-3.5" /> : <Pin className="size-3.5" />}
              {session.pinned ? t("contextMenu.unpin") : t("contextMenu.pin")}
            </DropdownMenuItem>
            <DropdownMenuSub>
              <DropdownMenuSubTrigger className="relative flex cursor-default select-none items-center gap-2 rounded-md px-2 py-1.5 text-sm outline-none focus:bg-accent focus:text-accent-foreground">
                <FolderInput className="size-3.5 text-muted-foreground" />
                {t("contextMenu.moveToProject")}
              </DropdownMenuSubTrigger>
              <DropdownMenuSubContent className="z-[80] min-w-[12.5rem] rounded-lg border border-border bg-popover p-1 shadow-xl">
                <DropdownMenuItem onSelect={() => onMove(session.id, null)}>
                  <span className="flex size-3.5 items-center justify-center">
                    {!session.projectId ? <Check className="size-3.5 text-primary" /> : null}
                  </span>
                  {t("common.outsideProjects")}
                </DropdownMenuItem>
                {projects.map((project) => (
                  <DropdownMenuItem
                    key={project.id}
                    onSelect={() => onMove(session.id, project.id)}
                  >
                    <span className="flex size-3.5 items-center justify-center">
                      {session.projectId === project.id ? (
                        <Check className="size-3.5 text-primary" />
                      ) : null}
                    </span>
                    <span className="truncate">{project.name}</span>
                  </DropdownMenuItem>
                ))}
              </DropdownMenuSubContent>
            </DropdownMenuSub>
            <DropdownMenuSeparator />
            <DropdownMenuItem
              className="text-destructive focus:text-destructive"
              onSelect={() => setConfirming(true)}
            >
              <Trash2 className="size-3.5" />
              {t("common.delete")}
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      </div>
      {confirming ? (
        <div
          className="mt-1 flex justify-end"
          onClick={(event) => event.stopPropagation()}
        >
          <ConfirmActions
            onConfirm={() => {
              setConfirming(false);
              onDelete(session.id);
            }}
            onCancel={() => setConfirming(false)}
          />
        </div>
      ) : null}
    </div>
  );
}

const ACTIVITY: Record<
  Exclude<SessionStatus, "idle">,
  { labelKey: "sidebar.status.streaming" | "sidebar.status.waitingApproval" | "sidebar.status.error"; dot: string; tone: string }
> = {
  streaming: {
    labelKey: "sidebar.status.streaming",
    dot: "animate-pulse-dot bg-info",
    tone: "text-info/90",
  },
  "waiting-approval": {
    labelKey: "sidebar.status.waitingApproval",
    dot: "bg-warning",
    tone: "text-warning",
  },
  error: {
    labelKey: "sidebar.status.error",
    dot: "bg-destructive",
    tone: "text-destructive",
  },
};

function SessionActivity({ status }: { status: SessionStatus }) {
  const { t } = useT();
  if (status === "idle") return null;
  const activity = ACTIVITY[status];
  const label = t(activity.labelKey);
  return (
    <span
      className={cn("ml-auto flex shrink-0 items-center gap-1", activity.tone)}
      title={label}
      aria-label={t("sidebar.statusAria", { label })}
    >
      <span className={cn("size-1.5 rounded-full", activity.dot)} />
      <span className="text-xs font-medium leading-none">{label}</span>
    </span>
  );
}

function McpFilterMenu({
  servers,
  value,
  onChange,
}: {
  servers: McpServer[];
  value: string | null;
  onChange: (value: string | null) => void;
}) {
  const { t } = useT();
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <button
          type="button"
          className="flex size-5 items-center justify-center rounded text-muted-foreground/60 transition-colors hover:bg-accent hover:text-foreground"
          aria-label={t("sidebar.filterByMcp")}
        >
          <SlidersHorizontal className="size-3.5" />
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" side="right" className="w-[15.5rem]">
        <DropdownMenuLabel>{t("sidebar.filterByMcp")}</DropdownMenuLabel>
        <DropdownMenuItem onSelect={() => onChange(null)}>
          <span className="flex size-3.5 items-center justify-center">
            {!value ? <Check className="size-3.5 text-primary" /> : null}
          </span>
          {t("sidebar.allConnectors")}
        </DropdownMenuItem>
        {servers.map((server) => (
          <DropdownMenuItem
            key={server.id}
            onSelect={() => onChange(server.id === value ? null : server.id)}
          >
            <span className="flex size-3.5 items-center justify-center">
              {value === server.id ? <Check className="size-3.5 text-primary" /> : null}
            </span>
            <span className="flex-1 truncate">{server.name}</span>
            <span
              className={cn(
                "size-1.5 rounded-full",
                server.enabled ? "bg-success/70" : "bg-muted-foreground/30",
              )}
            />
          </DropdownMenuItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

function QuickAction({
  icon,
  label,
  meta,
  onClick,
}: {
  icon: ReactNode;
  label: string;
  meta?: ReactNode;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className="flex w-full items-center gap-2.5 rounded-md px-2 py-1.5 text-left transition-colors hover:bg-sidebar-accent"
    >
      <span className="flex size-6 items-center justify-center rounded border border-sidebar-border bg-background/30 text-muted-foreground">
        {icon}
      </span>
      <span className="flex-1 truncate text-sm text-foreground/90">{label}</span>
      {meta}
    </button>
  );
}

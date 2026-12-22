import {
  Check,
  ChevronDown,
  Folder,
  FolderOpen,
  FolderPlus,
  GitBranch,
  GitMerge,
  Globe,
  Loader2,
  Settings,
  Trash2,
} from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import * as api from "@/lib/api";
import { useT } from "@/lib/i18n";
import { useApp } from "@/lib/store";
import type { WorktreeStatus } from "@/lib/types";
import { cn } from "@/lib/utils";

/** Extracts the last non-empty path segment from Windows or POSIX paths. */
export function folderBasename(path: string): string {
  const cleaned = path.replace(/[\\/]+$/, "");
  if (!cleaned) return path;
  const parts = cleaned.split(/[\\/]/);
  return parts[parts.length - 1] || cleaned;
}

/** Extracts the final summary line from `git diff --stat` output, if present. */
export function diffStatSummary(diffStat: string): string | null {
  const lines = diffStat
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean);
  return lines.length > 0 ? lines[lines.length - 1] : null;
}

const MAX_WORKTREE_PREVIEW_FILES = 5;

export function ComposerContextBar({ busy }: { busy: boolean }) {
  const { t } = useT();
  const projects = useApp((state) => state.projects);
  const activeProjectId = useApp((state) => state.activeProjectId);
  const activeSessionId = useApp((state) => state.activeSessionId);
  const sessions = useApp((state) => state.sessions);
  const selectProject = useApp((state) => state.selectProject);
  const moveSession = useApp((state) => state.moveSession);
  const addProjectFolder = useApp((state) => state.addProjectFolder);
  const openProjectSettings = useApp((state) => state.openProjectSettings);
  const createWorktree = useApp((state) => state.createWorktree);
  const mergeWorktree = useApp((state) => state.mergeWorktree);
  const discardWorktree = useApp((state) => state.discardWorktree);

  const [worktreeStatus, setWorktreeStatus] = useState<WorktreeStatus | null>(null);
  const [loadingWorktreeStatus, setLoadingWorktreeStatus] = useState(false);
  const [worktreeStatusError, setWorktreeStatusError] = useState(false);
  const [confirmingDiscard, setConfirmingDiscard] = useState(false);
  const statusReqRef = useRef(0);

  const activeSession = sessions.find((item) => item.id === activeSessionId) ?? null;
  const activeProject = projects.find((item) => item.id === activeProjectId) ?? null;
  const folders = activeProject?.folders ?? [];
  const primaryFolder = folders[0] ? folderBasename(folders[0]) : null;
  const extraFolders = folders.length > 1 ? folders.length - 1 : 0;

  useEffect(() => {
    statusReqRef.current += 1;
    setWorktreeStatus(null);
    setLoadingWorktreeStatus(false);
    setWorktreeStatusError(false);
    setConfirmingDiscard(false);
  }, [activeSession?.id, activeSession?.worktreeBranch]);

  const handleWorktreeMenuOpen = (open: boolean) => {
    setConfirmingDiscard(false);
    if (!open || !activeSession?.id || !activeSession.worktreeBranch) return;
    const seq = ++statusReqRef.current;
    setLoadingWorktreeStatus(true);
    setWorktreeStatusError(false);
    void api
      .getSessionWorktreeStatus(activeSession.id)
      .then((status) => {
        if (statusReqRef.current !== seq) return;
        setWorktreeStatus(status);
      })
      .catch(() => {
        if (statusReqRef.current !== seq) return;
        setWorktreeStatus(null);
        setWorktreeStatusError(true);
      })
      .finally(() => {
        if (statusReqRef.current === seq) {
          setLoadingWorktreeStatus(false);
        }
      });
  };

  const switchProject = async (targetProjectId: string | null) => {
    if (targetProjectId === activeProjectId) return;
    if (activeSessionId) {
      if (busy) return;
      await moveSession(activeSessionId, targetProjectId);
      return;
    }
    // Preserve typed draft and attachments when switching target project on an unsent chat.
    const prevDraft = useApp.getState().draft;
    const prevAttachments = useApp.getState().attachments;
    const prevQuotes = useApp.getState().composerQuotes;
    await selectProject(targetProjectId);
    if (prevDraft || prevAttachments.length > 0 || prevQuotes.length > 0) {
      useApp.setState({
        draft: prevDraft,
        attachments: prevAttachments,
        composerQuotes: prevQuotes,
      });
    }
  };

  const attachFolderToActiveProject = async () => {
    if (!activeProject) return;
    try {
      const folder = await api.pickFolder();
      if (folder) {
        await addProjectFolder(activeProject.id, folder);
      }
    } catch (error) {
      toast.error(t("composer.context.addFolderError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  };

  const openFolderAsProject = async () => {
    try {
      const folder = await api.pickFolder();
      if (!folder) return;
      const existing = projects.find((project) =>
        project.folders.some((item) => item.toLowerCase() === folder.toLowerCase()),
      );
      if (existing) {
        await switchProject(existing.id);
        return;
      }
      const created = await api.createProject({
        name: folderBasename(folder),
        description: "",
        folders: [folder],
        mcpIds: [],
      });
      useApp.setState((state) => ({ projects: [...state.projects, created] }));
      await switchProject(created.id);
    } catch (error) {
      toast.error(t("composer.context.addFolderError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  };

  return (
    <div
      data-testid="composer-context-bar"
      className="flex flex-wrap items-center gap-1 px-2 py-1 text-[0.8125rem] text-muted-foreground"
    >
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <button
            type="button"
            disabled={Boolean(activeSessionId) && busy}
            data-testid="composer-project-switcher"
            aria-label={t("composer.context.projectAria", {
              project: activeProject?.name ?? t("common.outsideProjects"),
            })}
            className="flex h-7 max-w-[16rem] items-center gap-1.5 rounded-lg px-2 text-[0.8125rem] text-muted-foreground transition-colors hover:bg-accent/70 hover:text-foreground disabled:opacity-50"
          >
            {activeProject ? (
              <Folder className="size-3.5 shrink-0 text-muted-foreground/80" />
            ) : (
              <Globe className="size-3.5 shrink-0 text-muted-foreground/80" />
            )}
            <span className="truncate font-medium text-foreground/85">
              {activeProject?.name ?? t("common.outsideProjects")}
            </span>
            <ChevronDown className="size-3 shrink-0 opacity-60" />
          </button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="start" side="top" className="w-[17rem]">
          <DropdownMenuLabel>{t("composer.context.projectMenuTitle")}</DropdownMenuLabel>
          <DropdownMenuItem
            onSelect={() => void switchProject(null)}
            className={cn("gap-2", !activeProject && "bg-accent/60")}
          >
            <span className="flex size-3.5 shrink-0 items-center justify-center">
              {!activeProject ? <Check className="size-3.5 text-primary" /> : null}
            </span>
            <Globe className="size-3.5 shrink-0 text-muted-foreground" />
            <span className="truncate">{t("common.outsideProjects")}</span>
          </DropdownMenuItem>
          {projects.length > 0 ? <DropdownMenuSeparator /> : null}
          {projects.map((project) => {
            const selected = project.id === activeProjectId;
            const folderHint = project.folders[0] ? folderBasename(project.folders[0]) : null;
            return (
              <DropdownMenuItem
                key={project.id}
                onSelect={() => void switchProject(project.id)}
                className={cn("gap-2", selected && "bg-accent/60")}
              >
                <span className="flex size-3.5 shrink-0 items-center justify-center">
                  {selected ? <Check className="size-3.5 text-primary" /> : null}
                </span>
                <Folder className="size-3.5 shrink-0 text-muted-foreground" />
                <span className="min-w-0 flex-1">
                  <span className="block truncate text-[0.8125rem] text-foreground">
                    {project.name}
                  </span>
                  {folderHint ? (
                    <span className="block truncate font-mono text-xs text-muted-foreground/65">
                      {folderHint}
                      {project.folders.length > 1 ? ` +${project.folders.length - 1}` : ""}
                    </span>
                  ) : null}
                </span>
              </DropdownMenuItem>
            );
          })}
          <DropdownMenuSeparator />
          <DropdownMenuItem onSelect={() => void openFolderAsProject()} className="gap-2">
            <FolderPlus className="size-3.5 shrink-0 text-muted-foreground" />
            <span>{t("composer.context.openFolderAsProject")}</span>
          </DropdownMenuItem>
          {activeProject ? (
            <DropdownMenuItem
              onSelect={() => void openProjectSettings(activeProject.id)}
              className="gap-2"
            >
              <Settings className="size-3.5 shrink-0 text-muted-foreground" />
              <span>{t("composer.context.projectSettings")}</span>
            </DropdownMenuItem>
          ) : null}
        </DropdownMenuContent>
      </DropdownMenu>

      {activeProject ? (
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <button
              type="button"
              data-testid="composer-folder-switcher"
              aria-label={t("composer.context.folderAria", {
                folder: primaryFolder ?? t("composer.context.noFolder"),
              })}
              className="flex h-7 max-w-[18rem] items-center gap-1.5 rounded-lg px-2 text-[0.8125rem] text-muted-foreground transition-colors hover:bg-accent/70 hover:text-foreground"
            >
              <FolderOpen className="size-3.5 shrink-0 text-muted-foreground/75" />
              <span className="truncate font-mono text-xs text-foreground/75">
                {primaryFolder ?? t("composer.context.noFolder")}
              </span>
              {extraFolders > 0 ? (
                <span className="shrink-0 rounded bg-accent/80 px-1 font-mono text-xs text-muted-foreground">
                  +{extraFolders}
                </span>
              ) : null}
              <ChevronDown className="size-3 shrink-0 opacity-60" />
            </button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="start" side="top" className="w-[20rem]">
            <DropdownMenuLabel>{t("composer.context.foldersMenuTitle")}</DropdownMenuLabel>
            {folders.length === 0 ? (
              <div className="px-2 py-1.5 text-xs text-muted-foreground/70">
                {t("composer.context.noFoldersAttached")}
              </div>
            ) : (
              folders.map((folder) => (
                <DropdownMenuItem
                  key={folder}
                  onSelect={() => void openProjectSettings(activeProject.id)}
                  title={folder}
                  className="gap-2"
                >
                  <FolderOpen className="size-3.5 shrink-0 text-muted-foreground" />
                  <span className="min-w-0 flex-1">
                    <span className="block truncate text-[0.8125rem] text-foreground">
                      {folderBasename(folder)}
                    </span>
                    <span className="block truncate font-mono text-xs text-muted-foreground/65">
                      {folder}
                    </span>
                  </span>
                </DropdownMenuItem>
              ))
            )}
            <DropdownMenuSeparator />
            <DropdownMenuItem onSelect={() => void attachFolderToActiveProject()} className="gap-2">
              <FolderPlus className="size-3.5 shrink-0 text-muted-foreground" />
              <span>{t("composer.context.addFolder")}</span>
            </DropdownMenuItem>
            <DropdownMenuItem
              onSelect={() => void openProjectSettings(activeProject.id)}
              className="gap-2"
            >
              <Settings className="size-3.5 shrink-0 text-muted-foreground" />
              <span>{t("composer.context.projectSettings")}</span>
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      ) : null}

      {activeProject && folders.length > 0 && activeSession ? (
        activeSession.worktreeBranch ? (
          <DropdownMenu onOpenChange={handleWorktreeMenuOpen}>
            <DropdownMenuTrigger asChild>
              <button
                type="button"
                disabled={busy}
                data-testid="composer-worktree-menu"
                title={activeSession.worktreePath ?? activeSession.worktreeBranch}
                className="flex h-7 max-w-[14rem] items-center gap-1 rounded-lg border border-primary/30 bg-primary/10 px-2 text-xs font-medium text-foreground transition-colors hover:bg-primary/15 disabled:opacity-50"
              >
                <GitBranch className="size-3 shrink-0 text-primary" />
                <span className="truncate font-mono">{activeSession.worktreeBranch}</span>
                <ChevronDown className="size-3 shrink-0 opacity-60" />
              </button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="start" side="top" className="w-[21rem]">
              <DropdownMenuLabel className="flex items-center justify-between gap-2">
                <span>{t("composer.worktree.menuTitle")}</span>
                {worktreeStatus?.baseBranch && worktreeStatus.baseBranch !== "HEAD" ? (
                  <span className="truncate font-mono text-xs font-normal text-muted-foreground">
                    → {worktreeStatus.baseBranch}
                  </span>
                ) : null}
              </DropdownMenuLabel>
              <div
                data-testid="worktree-status-summary"
                className="px-2 pb-2 pt-0.5 text-xs text-muted-foreground"
              >
                {loadingWorktreeStatus ? (
                  <div className="flex items-center gap-1.5 text-muted-foreground/80">
                    <Loader2 className="size-3 animate-spin" />
                    <span>{t("composer.worktree.loadingStatus")}</span>
                  </div>
                ) : worktreeStatusError || !worktreeStatus ? (
                  <div className="text-muted-foreground/70">
                    {t("composer.worktree.statusUnavailable")}
                  </div>
                ) : (
                  <div className="space-y-1.5">
                    <div className="flex flex-wrap items-center gap-1.5">
                      {worktreeStatus.aheadCommits > 0 ? (
                        <span className="rounded bg-primary/12 px-1.5 py-0.5 font-mono text-xs text-foreground">
                          {t("composer.worktree.ahead", { count: worktreeStatus.aheadCommits })}
                        </span>
                      ) : null}
                      {worktreeStatus.dirtyFiles.length > 0 ? (
                        <span className="rounded bg-warning/15 px-1.5 py-0.5 font-mono text-xs text-foreground">
                          {t("composer.worktree.dirtyCount", {
                            count: worktreeStatus.dirtyFiles.length,
                          })}
                        </span>
                      ) : (
                        <span className="text-muted-foreground/80">
                          {t("composer.worktree.clean")}
                        </span>
                      )}
                    </div>
                    {worktreeStatus.dirtyFiles.length > 0 ? (
                      <div className="max-h-24 overflow-y-auto rounded-md border border-border/70 bg-muted/40 px-2 py-1 font-mono text-xs text-foreground/85">
                        {worktreeStatus.dirtyFiles
                          .slice(0, MAX_WORKTREE_PREVIEW_FILES)
                          .map((entry) => (
                            <div key={entry} className="truncate" title={entry}>
                              {entry}
                            </div>
                          ))}
                        {worktreeStatus.dirtyFiles.length > MAX_WORKTREE_PREVIEW_FILES ? (
                          <div className="text-muted-foreground">
                            {t("composer.worktree.moreFiles", {
                              count:
                                worktreeStatus.dirtyFiles.length - MAX_WORKTREE_PREVIEW_FILES,
                            })}
                          </div>
                        ) : null}
                      </div>
                    ) : null}
                    {diffStatSummary(worktreeStatus.diffStat) ? (
                      <div className="truncate font-mono text-xs text-muted-foreground/80">
                        {diffStatSummary(worktreeStatus.diffStat)}
                      </div>
                    ) : null}
                  </div>
                )}
              </div>
              <DropdownMenuSeparator />
              <DropdownMenuItem
                disabled={busy}
                onSelect={() => void mergeWorktree()}
                className="gap-2"
              >
                <GitMerge className="size-3.5 shrink-0 text-muted-foreground" />
                <span>
                  {worktreeStatus?.baseBranch && worktreeStatus.baseBranch !== "HEAD"
                    ? t("composer.worktree.mergeInto", { branch: worktreeStatus.baseBranch })
                    : t("composer.worktree.merge")}
                </span>
              </DropdownMenuItem>
              <DropdownMenuItem
                disabled={busy}
                onSelect={(event) => {
                  if (!confirmingDiscard) {
                    event.preventDefault();
                    setConfirmingDiscard(true);
                    return;
                  }
                  setConfirmingDiscard(false);
                  void discardWorktree();
                }}
                className={cn(
                  "gap-2 text-destructive focus:text-destructive",
                  confirmingDiscard && "bg-destructive/15 font-medium",
                )}
              >
                <Trash2 className="size-3.5 shrink-0" />
                <span>
                  {confirmingDiscard
                    ? t("composer.worktree.confirmDiscard")
                    : t("composer.worktree.discard")}
                </span>
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
        ) : (
          <button
            type="button"
            disabled={busy}
            onClick={() => void createWorktree()}
            title={t("composer.worktree.create")}
            aria-label={t("composer.worktree.create")}
            className="flex size-7 items-center justify-center rounded-lg text-muted-foreground/75 transition-colors hover:bg-accent/70 hover:text-foreground disabled:opacity-50"
          >
            <GitBranch className="size-3.5" />
          </button>
        )
      ) : null}
    </div>
  );
}

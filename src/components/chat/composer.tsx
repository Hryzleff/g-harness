import {
  ArrowUp,
  Brain,
  Check,
  ChevronDown,
  Eye,
  FileSpreadsheet,
  FileText,
  Hand,
  Image as ImageIcon,
  LockKeyhole,
  MessageCircleQuestion,
  Paperclip,
  Search,
  Settings2,
  ShieldCheck,
  Sparkles,
  Square,
  Target,
  Wrench,
  X,
  Zap,
} from "lucide-react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { useEffect, useMemo, useRef, useState } from "react";
import { toast } from "sonner";
import { ProviderIcon, resolveProviderIcon } from "@/components/brand/provider-icons";
import { Badge } from "@/components/reui/badge";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Kbd } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { Tooltip } from "@/components/ui/tooltip";
import { isImageAttachment, isTauri } from "@/lib/api";
import { activeSkillCount, skillsForChat } from "@/lib/chat-skills";
import { openContextMenu } from "@/lib/context-menu";
import { formatPlural, t as translate, useT } from "@/lib/i18n";
import { chatPlurals } from "@/lib/i18n/messages/chat";
import {
  activeToolCount,
  modelGroups,
  recentModelOptions,
  shortModelName,
  type ModelOption,
} from "@/lib/model-picker";
import { previewQuoteLine } from "@/lib/selection-quote";
import { useApp } from "@/lib/store";
import { ContextUsage } from "./context-usage";
import { ComposerContextBar } from "./composer-context-bar";
import { DlpVaultPill } from "./dlp-vault-pill";
import { THINKING_LEVELS, type SlashCommand } from "@/lib/types";
import { cn, formatBytes } from "@/lib/utils";

export function Composer() {
  const { t, locale } = useT();
  const draft = useApp((state) => state.draft);
  const composerQuotes = useApp((state) => state.composerQuotes);
  const removeComposerQuote = useApp((state) => state.removeComposerQuote);
  const clearComposerQuotes = useApp((state) => state.clearComposerQuotes);
  const sideQuestionComposer = useApp((state) => state.sideQuestionComposer);
  const setSideQuestionDraft = useApp((state) => state.setSideQuestionDraft);
  const removeSideQuestionQuote = useApp((state) => state.removeSideQuestionQuote);
  const closeSideQuestionComposer = useApp((state) => state.closeSideQuestionComposer);
  const submitSideQuestionComposer = useApp((state) => state.submitSideQuestionComposer);
  const attachments = useApp((state) => state.attachments);
  const servers = useApp((state) => state.servers);
  const sessionMcp = useApp((state) => state.sessionMcp);
  const sessions = useApp((state) => state.sessions);
  const activeSessionId = useApp((state) => state.activeSessionId);
  const activeProjectId = useApp((state) => state.activeProjectId);
  const modelConnections = useApp((state) => state.modelConnections);
  const activeConnectionId = useApp((state) => state.activeConnectionId);
  const activeModelId = useApp((state) => state.activeModelId);
  const thinkingLevel = useApp((state) => state.thinkingLevel);
  const executionMode = useApp((state) => state.executionMode);
  const setThinking = useApp((state) => state.setThinking);
  const setExecutionMode = useApp((state) => state.setExecutionMode);
  const setDraft = useApp((state) => state.setDraft);
  const addAttachments = useApp((state) => state.addAttachments);
  const attachPaths = useApp((state) => state.attachPaths);
  const removeAttachment = useApp((state) => state.removeAttachment);
  const send = useApp((state) => state.send);
  const cancel = useApp((state) => state.cancel);
  const setModel = useApp((state) => state.setModel);
  const toggleSessionMcp = useApp((state) => state.toggleSessionMcp);
  const openPanel = useApp((state) => state.openPanel);
  const slashCommands = useApp((state) => state.slashCommands);
  const skills = useApp((state) => state.skills);
  const projects = useApp((state) => state.projects);
  const refreshSkills = useApp((state) => state.refreshSkills);
  const refreshGlobalSkills = useApp((state) => state.refreshGlobalSkills);
  const toggleProjectSkill = useApp((state) => state.toggleProjectSkill);
  const toggleGlobalSkill = useApp((state) => state.toggleGlobalSkill);
  const openProjectSettings = useApp((state) => state.openProjectSettings);
  const loadingMessages = useApp((state) => state.loadingMessages);
  const contextStats = useApp((state) =>
    state.activeSessionId ? (state.contextStats[state.activeSessionId] ?? null) : null,
  );
  const draftContextStats = useApp((state) => state.draftContextStats);
  const draftContextLoading = useApp((state) => state.draftContextLoading);
  const refreshContextPreview = useApp((state) => state.refreshContextPreview);
  const compactContext = useApp((state) => state.compactContext);

  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const modelSearchInputRef = useRef<HTMLInputElement>(null);
  const [slashIndex, setSlashIndex] = useState(0);
  const [slashDismissed, setSlashDismissed] = useState(false);
  const [dragging, setDragging] = useState(false);
  const [modelMenuOpen, setModelMenuOpen] = useState(false);
  const [modelSearch, setModelSearch] = useState("");
  const [skillsError, setSkillsError] = useState<string | null>(null);
  const skillsRefreshKey = useRef<string | null>(null);

  useEffect(() => {
    if (!modelMenuOpen) return;
    const frame = requestAnimationFrame(() => {
      modelSearchInputRef.current?.focus();
    });
    return () => cancelAnimationFrame(frame);
  }, [modelMenuOpen]);

  // Files dropped anywhere on the window land in the same attachment list as the
  // paperclip: the backend stats each path, so a folder or a path that vanished
  // mid-drag is refused with its reason instead of attaching an empty entry.
  useEffect(() => {
    if (!isTauri) return;
    let dispose: (() => void) | undefined;
    let cancelled = false;
    void getCurrentWebview()
      .onDragDropEvent((event) => {
        const payload = event.payload;
        if (payload.type === "enter" || payload.type === "over") {
          setDragging(true);
          return;
        }
        setDragging(false);
        if (payload.type === "drop" && payload.paths.length) void attachPaths(payload.paths);
      })
      .then((unlisten) => {
        if (cancelled) unlisten();
        else dispose = unlisten;
      })
      .catch((error: unknown) => {
        toast.error(translate("composer.dragDropUnavailable"), {
          description: error instanceof Error ? error.message : String(error),
        });
      });
    return () => {
      cancelled = true;
      dispose?.();
    };
  }, [attachPaths]);

  const session = sessions.find((item) => item.id === activeSessionId);
  const activeConnection =
    modelConnections.find(
      (connection) => connection.id === (session?.connectionId ?? activeConnectionId),
    ) ?? modelConnections[0];
  const activeModel =
    session?.modelId ??
    activeModelId ??
    activeConnection?.defaultModelId ??
    activeConnection?.models[0] ??
    "";
  const activeTarget = useMemo(
    () =>
      activeConnection && activeModel
        ? { connectionId: activeConnection.id, modelId: activeModel }
        : null,
    [activeConnection, activeModel],
  );
  const groups = useMemo(
    () => modelGroups(modelConnections, modelSearch, activeTarget),
    [modelConnections, modelSearch, activeTarget],
  );
  const recentOptions = useMemo(
    () => recentModelOptions(modelConnections, sessions, activeTarget),
    [modelConnections, sessions, activeTarget],
  );
  const modelQuery = modelSearch.trim();
  const activeIcon = resolveProviderIcon(activeConnection?.provider ?? "", activeConnection?.name);
  // Only the visible chat decides whether the composer is blocked: a background
  // session streaming on its own must not freeze this input.
  //
  // The selector returns a scalar, never `state.isSessionBusy` itself: a stable
  // function reference never changes, so zustand would keep this component from
  // re-rendering and the stop button would stay stuck after Stop.
  const busy = useApp((state) =>
    state.activeSessionId ? state.isSessionBusy(state.activeSessionId) : false,
  );
  const streamingHere = busy;

  const slashQuery = /^\/([^\s]*)$/.exec(draft)?.[1].toLowerCase() ?? null;
  const slashMatches = useMemo(() => {
    if (slashQuery === null) return [];
    return slashCommands
      .filter(
        (command) =>
          command.name.toLowerCase().includes(slashQuery) ||
          command.description.toLowerCase().includes(slashQuery),
      )
      .slice(0, 8);
  }, [slashCommands, slashQuery]);
  const slashOpen = slashQuery !== null && !slashDismissed && slashMatches.length > 0;

  useEffect(() => {
    setSlashIndex(0);
  }, [slashQuery]);

  const activeMcp = useMemo(
    () => servers.filter((server) => server.enabled && sessionMcp.includes(server.id)),
    [servers, sessionMcp],
  );

  const activeProject = projects.find((project) => project.id === activeProjectId) ?? null;
  const chatSkills = useMemo(
    () => skillsForChat(skills, activeProjectId),
    [skills, activeProjectId],
  );
  const projectSkillIds = useMemo(
    () => new Set(activeProject?.enabledSkillIds ?? []),
    [activeProject?.enabledSkillIds],
  );
  // Project enablement lives in `enabledSkillIds`; a global row's own flag is
  // the global profile's truth, not the active project's.
  const enabledSkillCount = activeProjectId
    ? activeSkillCount(chatSkills, projectSkillIds)
    : activeSkillCount(chatSkills);
  // One number for the single tools button: this chat's MCP servers plus its
  // enabled skills, so the composer row never grows a pill per connector.
  const activeTools = activeToolCount(activeMcp.length, enabledSkillCount);
  const executionModes = [
    {
      id: "readonly" as const,
      label: t("composer.mode.readonly.label"),
      description: t("composer.mode.readonly.description"),
      icon: <LockKeyhole className="size-3.5" />,
    },
    {
      id: "manual" as const,
      label: t("composer.mode.manual.label"),
      description: t("composer.mode.manual.description"),
      icon: <Hand className="size-3.5" />,
    },
    {
      id: "smart" as const,
      label: t("composer.mode.smart.label"),
      description: t("composer.mode.smart.description"),
      icon: <ShieldCheck className="size-3.5" />,
    },
    {
      id: "auto" as const,
      label: t("composer.mode.auto.label"),
      description: t("composer.mode.auto.description"),
      icon: <Zap className="size-3.5" />,
    },
  ];
  const currentModeLabel =
    executionModes.find((mode) => mode.id === executionMode)?.label ?? executionMode;

  useEffect(() => {
    setSkillsError(null);
  }, [activeProjectId]);

  useEffect(() => {
    // A cold mount can race the store refresh: ask once per profile when the
    // authoritative list has nothing to show. A later empty result must not
    // loop forever on a failing backend.
    const key = activeProjectId ? `project:${activeProjectId}` : "global";
    if (chatSkills.length > 0 || skillsRefreshKey.current === key) return;
    skillsRefreshKey.current = key;
    if (activeProjectId) void refreshSkills();
    else void refreshGlobalSkills();
  }, [activeProjectId, chatSkills.length, refreshSkills, refreshGlobalSkills]);

  useEffect(() => {
    const element = textareaRef.current;
    if (!element) return;
    element.style.height = "0px";
    element.style.height = `${Math.min(element.scrollHeight, 200)}px`;
  }, [draft]);

  // The composer shows prompt weight before the first session exists.
  useEffect(() => {
    if (!activeSessionId) void refreshContextPreview();
  }, [
    activeSessionId,
    activeConnectionId,
    activeModelId,
    activeProjectId,
    executionMode,
    sessionMcp,
    refreshContextPreview,
  ]);

  const canSend =
    !busy && (Boolean(draft.trim()) || attachments.length > 0 || composerQuotes.length > 0);
  const submit = () => {
    if (!canSend) return;
    void send();
  };

  const applySlash = (command: SlashCommand) => {
    setDraft(`/${command.name} `);
    setSlashDismissed(false);
    window.setTimeout(() => textareaRef.current?.focus(), 0);
  };

  return (
    <div className="shrink-0 px-8 pb-4 pt-2">
      <div className="mx-auto w-full max-w-[58rem]">
        {sideQuestionComposer ? (
          <div
            data-testid="composer-side-question-bar"
            className="mb-2 overflow-hidden rounded-xl border border-border bg-card shadow-[0_12px_32px_-20px_rgba(0,0,0,0.35)] dark:shadow-[0_14px_40px_-22px_rgba(0,0,0,0.9)]"
          >
            <div className="flex items-center gap-2 border-b border-border/60 bg-accent/35 px-3 py-1.5">
              <MessageCircleQuestion className="size-3.5 shrink-0 text-foreground/75" />
              <span className="text-[0.8125rem] font-medium text-foreground">
                {t("selection.sideQuestion")}
              </span>
              <span className="text-[0.75rem] text-muted-foreground">
                {t("selection.sideQuestionHint")}
              </span>
              <button
                type="button"
                onClick={closeSideQuestionComposer}
                aria-label={t("selection.cancelSideQuestion")}
                className="ml-auto flex size-6 items-center justify-center rounded text-muted-foreground/70 transition-colors hover:bg-accent hover:text-foreground"
              >
                <X className="size-3.5" />
              </button>
            </div>
            {sideQuestionComposer.quotes.length > 0 ? (
              <div className="space-y-1 px-3 pt-2">
                {sideQuestionComposer.quotes.map((quote) => (
                  <div
                    key={quote.id}
                    className="flex items-center gap-1.5 border-l-2 border-foreground/30 pl-2.5 text-[0.8125rem] text-muted-foreground"
                  >
                    <span className="min-w-0 flex-1 truncate">{previewQuoteLine(quote.text)}</span>
                    <button
                      type="button"
                      onClick={() => removeSideQuestionQuote(quote.id)}
                      aria-label={t("selection.removeQuote")}
                      className="flex size-5 shrink-0 items-center justify-center rounded text-muted-foreground/60 transition-colors hover:bg-accent hover:text-foreground"
                    >
                      <X className="size-3" />
                    </button>
                  </div>
                ))}
              </div>
            ) : null}
            <div className="flex items-center gap-2 px-3 py-2">
              <input
                id="side-question-input"
                type="text"
                value={sideQuestionComposer.draft}
                onChange={(event) => setSideQuestionDraft(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key === "Escape") {
                    event.preventDefault();
                    closeSideQuestionComposer();
                    return;
                  }
                  if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
                    event.preventDefault();
                    void submitSideQuestionComposer();
                  }
                }}
                placeholder={t("selection.sideQuestionPlaceholder")}
                className="min-w-0 flex-1 bg-transparent text-[0.875rem] text-foreground outline-none placeholder:text-muted-foreground/55"
              />
              <Button
                type="button"
                size="icon-sm"
                onClick={() => void submitSideQuestionComposer()}
                disabled={!sideQuestionComposer.draft.trim()}
                aria-label={t("composer.send")}
                className="size-7 shrink-0 rounded-lg"
              >
                <ArrowUp className="size-4" />
              </Button>
            </div>
          </div>
        ) : null}
        <div className="relative rounded-xl border border-border bg-card transition-colors focus-within:border-foreground/30">
          <div className="rounded-t-xl border-b border-border/50 bg-muted/20 px-1 py-0.5">
            <ComposerContextBar busy={busy} />
          </div>
          {dragging ? (
            <div className="pointer-events-none absolute inset-0 z-40 flex items-center justify-center rounded-xl border-2 border-dashed border-primary/35 bg-background/85 backdrop-blur-[1px]">
              <div className="flex items-center gap-2 rounded-lg border border-border bg-card px-3 py-2 text-sm font-medium text-foreground shadow-sm">
                <Paperclip className="size-4 text-muted-foreground" />
                {t("composer.dropToAttach")}
              </div>
            </div>
          ) : null}
          {slashOpen ? (
            <div className="absolute inset-x-2 bottom-[calc(100%+6px)] z-30 overflow-hidden rounded-lg border border-border bg-popover text-popover-foreground shadow-[0_20px_50px_-24px_rgba(0,0,0,0.55)]">
              <div className="flex items-center justify-between border-b border-border/70 px-2.5 py-1.5">
                <span className="text-xs font-medium uppercase tracking-[0.1em] text-muted-foreground/70">
                  {t("composer.slashCommands")}
                </span>
                <span className="font-mono text-xs text-muted-foreground/50">
                  {slashMatches.length}
                </span>
              </div>
              <div className="max-h-[264px] overflow-y-auto py-1">
                {slashMatches.map((command, index) => {
                  return (
                    <button
                      key={command.name}
                      type="button"
                      onMouseDown={(event) => event.preventDefault()}
                      onMouseEnter={() => setSlashIndex(index)}
                      onClick={() => applySlash(command)}
                      className={cn(
                        "flex w-full items-start gap-2 px-2.5 py-1.5 text-left transition-colors",
                        index === slashIndex ? "bg-accent/70" : "hover:bg-accent/40",
                      )}
                    >
                      <span className="mt-0.5 flex size-6 shrink-0 items-center justify-center rounded border border-border/70 bg-background/40 text-muted-foreground">
                        <SlashIcon command={command} />
                      </span>
                      <span className="min-w-0 flex-1">
                        <span className="flex items-center gap-1.5">
                          <span className="truncate font-mono text-[0.8125rem] font-medium text-foreground">
                            /{command.name}
                          </span>
                          {command.argumentHint ? (
                            <span className="truncate font-mono text-xs text-muted-foreground/55">
                              {command.argumentHint}
                            </span>
                          ) : null}
                        </span>
                        <span className="mt-0.5 block truncate text-xs text-muted-foreground">
                          {command.description}
                        </span>
                      </span>
                      <Badge
                        variant={
                          command.source === "Builtin"
                            ? "default"
                            : command.source === "Global"
                              ? "info"
                              : "success"
                        }
                        size="xs"
                        className="mt-0.5"
                      >
                        {command.source === "Builtin"
                          ? t("composer.slashSource.builtin")
                          : command.source === "Global"
                            ? t("composer.slashSource.global")
                            : t("composer.slashSource.project")}
                      </Badge>
                    </button>
                  );
                })}
              </div>
              <div className="flex items-center gap-1 border-t border-border/70 px-2.5 py-1 text-xs text-muted-foreground/55">
                <Kbd className="text-xs">↑ ↓</Kbd>
                {t("composer.slashHint.select")}
                <Kbd className="text-xs">Enter</Kbd>
                {t("composer.slashHint.insert")}
                <Kbd className="text-xs">Esc</Kbd>
                {t("composer.slashHint.close")}
                <span className="ml-auto font-mono">{t("composer.promptTemplates")}</span>
              </div>
            </div>
          ) : null}
          {composerQuotes.length > 0 ? (
            <div data-testid="composer-quotes-bar" className="space-y-1 px-3 pt-2.5">
              {composerQuotes.map((quote) => (
                <div
                  key={quote.id}
                  className="flex items-center gap-2 rounded-md border border-border/60 bg-background/45 py-1 pl-2.5 pr-1 text-[0.8125rem] text-muted-foreground"
                >
                  <span className="min-w-0 flex-1 truncate border-l-2 border-foreground/35 pl-2 text-foreground/85">
                    {previewQuoteLine(quote.text)}
                  </span>
                  <button
                    type="button"
                    onClick={() => removeComposerQuote(quote.id)}
                    aria-label={t("selection.removeQuote")}
                    className="flex size-6 shrink-0 items-center justify-center rounded text-muted-foreground/60 transition-colors hover:bg-accent hover:text-foreground"
                  >
                    <X className="size-3.5" />
                  </button>
                </div>
              ))}
            </div>
          ) : null}
          {attachments.length > 0 ? (
            <div className="flex flex-wrap gap-1.5 px-3 pt-2.5">
              {attachments.map((file) => {
                // The picker accepts images as well as documents, so an image
                // must not wear a document icon.
                const Icon = isImageAttachment(file.name)
                  ? ImageIcon
                  : /csv|xls/i.test(file.kind)
                    ? FileSpreadsheet
                    : FileText;
                return (
                  <div
                    key={file.path}
                    className="group flex h-7 items-center gap-1.5 rounded-md border border-border/70 bg-background/50 pl-2 pr-1 text-xs text-muted-foreground"
                  >
                    <Icon className="size-3.5 shrink-0 text-muted-foreground/70" />
                    <span className="max-w-[12rem] truncate text-foreground/85">{file.name}</span>
                    {file.size ? (
                      <span className="font-mono text-xs tabular-nums text-muted-foreground/55">
                        {formatBytes(file.size)}
                      </span>
                    ) : null}
                    <button
                      type="button"
                      onClick={() => removeAttachment(file.path)}
                      className="flex size-5 items-center justify-center rounded text-muted-foreground/60 transition-colors hover:bg-accent hover:text-foreground"
                      aria-label={t("composer.removeAttachment")}
                    >
                      <X className="size-3" />
                    </button>
                  </div>
                );
              })}
            </div>
          ) : null}

          <textarea
            id="composer-input"
            ref={textareaRef}
            data-custom-context-menu
            onContextMenu={(event) => {
              event.preventDefault();
              openContextMenu({ kind: "composer" }, event);
            }}
            rows={1}
            value={draft}
            onChange={(event) => {
              setDraft(event.target.value);
              setSlashDismissed(false);
            }}
            onKeyDown={(event) => {
              if (slashOpen) {
                if (event.key === "ArrowDown") {
                  event.preventDefault();
                  setSlashIndex((index) => (index + 1) % slashMatches.length);
                  return;
                }
                if (event.key === "ArrowUp") {
                  event.preventDefault();
                  setSlashIndex(
                    (index) => (index - 1 + slashMatches.length) % slashMatches.length,
                  );
                  return;
                }
                if ((event.key === "Enter" && !event.shiftKey) || event.key === "Tab") {
                  event.preventDefault();
                  const selected = slashMatches[slashIndex] ?? slashMatches[0];
                  if (selected) applySlash(selected);
                  return;
                }
                if (event.key === "Escape") {
                  event.preventDefault();
                  setSlashDismissed(true);
                  return;
                }
              }
              if (event.key === "Escape" && composerQuotes.length > 0) {
                event.preventDefault();
                clearComposerQuotes();
                return;
              }
              if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
                event.preventDefault();
                submit();
              }
            }}
            placeholder={
              activeSessionId
                ? t("composer.placeholder.session")
                : t("composer.placeholder.empty")
            }
            className="block max-h-[200px] min-h-[54px] w-full resize-none bg-transparent px-3.5 pb-1 pt-3 text-[0.9375rem] leading-[1.7] text-foreground outline-none placeholder:text-muted-foreground/70"
          />

          <div className="flex flex-wrap items-center justify-between gap-2 px-2 pb-2 pt-1">
            <div className="flex min-w-0 flex-wrap items-center gap-1">
              <DropdownMenu
                open={modelMenuOpen}
                onOpenChange={(open) => {
                  setModelMenuOpen(open);
                  if (!open) setModelSearch("");
                }}
              >
                <DropdownMenuTrigger asChild>
                  <button
                    type="button"
                    aria-label={t("composer.model.aria", {
                      connection: activeConnection?.name ?? t("composer.model.notSelected"),
                      model: activeModel || "—",
                    })}
                    title={`${activeConnection?.name ?? t("composer.model.noConnection")} · ${activeModel || "—"}`}
                    className="flex h-7 max-w-[15rem] shrink-0 items-center gap-1.5 rounded-md px-1.5 text-xs transition-colors hover:bg-accent"
                  >
                    <ProviderIcon id={activeIcon} className="size-3.5 text-foreground/80" />
                    <span className="min-w-0 truncate text-[0.8125rem] font-medium text-foreground/85">
                      {shortModelName(activeModel)}
                    </span>
                    <ChevronDown className="size-3 shrink-0 text-muted-foreground/50" />
                  </button>
                </DropdownMenuTrigger>
                <DropdownMenuContent
                  side="top"
                  align="start"
                  sideOffset={8}
                  data-testid="model-picker-content"
                  onKeyDown={(event) => {
                    const input = modelSearchInputRef.current;
                    if (!input || document.activeElement === input) return;
                    if (event.key === "Backspace") {
                      event.preventDefault();
                      setModelSearch((prev) => prev.slice(0, -1));
                      input.focus();
                    } else if (
                      event.key.length === 1 &&
                      !event.ctrlKey &&
                      !event.metaKey &&
                      !event.altKey
                    ) {
                      event.preventDefault();
                      setModelSearch((prev) => prev + event.key);
                      input.focus();
                    }
                  }}
                  className="flex h-[min(25rem,var(--radix-dropdown-menu-content-available-height))] w-[24rem] flex-col overflow-hidden p-0"
                >
                  <div className="shrink-0 border-b border-border/60 p-2">
                    <div className="relative">
                      <Search className="pointer-events-none absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground/50" />
                      <input
                        ref={modelSearchInputRef}
                        value={modelSearch}
                        onChange={(event) => setModelSearch(event.target.value)}
                        onKeyDown={(event) => {
                          if (event.key === "Enter") {
                            const firstMatch =
                              (modelQuery ? groups[0]?.models[0] : recentOptions[0]) ??
                              groups[0]?.models[0];
                            if (firstMatch) {
                              event.preventDefault();
                              void setModel(firstMatch.connectionId, firstMatch.modelId);
                              setModelMenuOpen(false);
                              setModelSearch("");
                            }
                            return;
                          }
                          if (
                            event.key !== "Escape" &&
                            event.key !== "ArrowDown" &&
                            event.key !== "ArrowUp"
                          ) {
                            event.stopPropagation();
                          }
                        }}
                        placeholder={t("composer.model.search")}
                        className="h-8 w-full rounded-md border border-border bg-background/50 pl-8 pr-7 text-xs text-foreground outline-none placeholder:text-muted-foreground/50 focus:border-ring/60"
                      />
                      {modelSearch ? (
                        <button
                          type="button"
                          onClick={() => {
                            setModelSearch("");
                            modelSearchInputRef.current?.focus();
                          }}
                          aria-label={t("common.close")}
                          className="absolute right-1.5 top-1/2 flex size-5 -translate-y-1/2 items-center justify-center rounded text-muted-foreground/60 transition-colors hover:bg-accent hover:text-foreground"
                        >
                          <X className="size-3" />
                        </button>
                      ) : null}
                    </div>
                  </div>
                  <div
                    data-testid="model-picker-list"
                    className="min-h-0 flex-1 overflow-y-auto overscroll-contain p-1"
                  >
                    {recentOptions.length > 0 && !modelQuery ? (
                      <>
                        <DropdownMenuLabel>{t("composer.model.recent")}</DropdownMenuLabel>
                        {recentOptions.map((option) => (
                          <ModelRow
                            key={`recent-${option.connectionId}-${option.modelId}`}
                            option={option}
                            showProvider
                            onSelect={() => void setModel(option.connectionId, option.modelId)}
                          />
                        ))}
                        <DropdownMenuSeparator />
                      </>
                    ) : null}
                    {groups.map((group) => (
                      <div key={group.connectionId} className="pb-1">
                        <DropdownMenuLabel className="flex items-center gap-1.5">
                          <ProviderIcon
                            id={group.iconId}
                            className="size-4 text-foreground/85"
                          />
                          <span className="min-w-0 truncate normal-case tracking-normal text-[0.8125rem] font-medium text-foreground/80">
                            {group.connectionName}
                          </span>
                          <span className="ml-auto shrink-0 font-mono text-[0.75rem] normal-case tracking-normal text-muted-foreground/50">
                            {group.provider}
                          </span>
                        </DropdownMenuLabel>
                        {group.models.map((option) => (
                          <ModelRow
                            key={`${option.connectionId}-${option.modelId}`}
                            option={option}
                            onSelect={() => void setModel(option.connectionId, option.modelId)}
                          />
                        ))}
                      </div>
                    ))}
                    {groups.length === 0 ? (
                      <div className="px-2 py-8 text-center text-xs text-muted-foreground">
                        {t("composer.model.empty")}
                      </div>
                    ) : null}
                  </div>
                  <div className="shrink-0 border-t border-border/60 p-1">
                    <DropdownMenuItem onSelect={() => openPanel("settings")}>
                      <Settings2 className="size-3.5" />
                      {t("composer.model.configure")}
                    </DropdownMenuItem>
                  </div>
                </DropdownMenuContent>
              </DropdownMenu>

              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <button
                    type="button"
                    aria-label={t("composer.thinking.aria", { level: thinkingLevel })}
                    title={t("composer.thinking.aria", { level: thinkingLevel })}
                    className="flex h-7 shrink-0 items-center gap-1 rounded-md px-1.5 text-xs text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
                  >
                    <Brain className="size-3.5 text-muted-foreground/60" />
                    <span className="font-mono text-[0.75rem]">{thinkingLevel}</span>
                  </button>
                </DropdownMenuTrigger>
                <DropdownMenuContent side="top" align="start" sideOffset={8} className="w-[12.5rem]">
                  <DropdownMenuLabel>{t("composer.thinking.label")}</DropdownMenuLabel>
                  {THINKING_LEVELS.map((level) => (
                    <DropdownMenuItem
                      key={level}
                      onSelect={() => void setThinking(level)}
                      className={cn(level === thinkingLevel && "bg-accent/60")}
                    >
                      <span className="flex w-4 shrink-0 items-center justify-center">
                        {level === thinkingLevel ? (
                          <Check className="size-3.5 text-primary" />
                        ) : null}
                      </span>
                      {level}
                    </DropdownMenuItem>
                  ))}
                </DropdownMenuContent>
              </DropdownMenu>

              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <button
                    type="button"
                    aria-label={t("composer.mode.aria", { mode: currentModeLabel })}
                    className="flex h-7 shrink-0 items-center gap-1 rounded-md px-2 text-xs text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
                  >
                    {executionMode === "readonly" ? (
                      <LockKeyhole className="size-3.5 text-muted-foreground" />
                    ) : executionMode === "manual" ? (
                      <Hand className="size-3.5 text-warning/80" />
                    ) : executionMode === "auto" ? (
                      <Zap className="size-3.5 text-success/85" />
                    ) : (
                      <ShieldCheck className="size-3.5 text-info/85" />
                    )}
                    {currentModeLabel}
                  </button>
                </DropdownMenuTrigger>
                <DropdownMenuContent side="top" align="start" sideOffset={8} className="w-[280px]">
                  <DropdownMenuLabel>{t("composer.mode.label")}</DropdownMenuLabel>
                  {executionModes.map((mode) => (
                    <DropdownMenuItem
                      key={mode.id}
                      onSelect={() => void setExecutionMode(mode.id)}
                      className={cn("items-start py-2", mode.id === executionMode && "bg-accent/60")}
                    >
                      <span className="mt-0.5 shrink-0 text-muted-foreground">{mode.icon}</span>
                      <div className="min-w-0">
                        <div className="text-[0.8125rem] font-medium text-foreground">{mode.label}</div>
                        <div className="mt-0.5 text-xs leading-relaxed text-muted-foreground">
                          {mode.description}
                        </div>
                      </div>
                    </DropdownMenuItem>
                  ))}
                </DropdownMenuContent>
              </DropdownMenu>

              <span className="h-3 w-px shrink-0 bg-border" />

              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <button
                    type="button"
                    aria-label={t("composer.tools.aria", {
                      count: activeTools,
                      word: formatPlural(activeTools, chatPlurals.activeTool, locale),
                    })}
                    title={t("composer.tools.title")}
                    className="flex h-7 shrink-0 items-center gap-1.5 rounded-md px-2 text-xs text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
                  >
                    <Wrench className="size-3.5" />
                    <span className="font-mono text-[0.75rem] tabular-nums">{activeTools}</span>
                  </button>
                </DropdownMenuTrigger>
                <DropdownMenuContent side="top" align="start" sideOffset={8} className="w-[23rem]">
                  <DropdownMenuLabel className="flex items-center justify-between gap-2">
                    <span>{t("composer.mcp.title")}</span>
                    <span className="font-mono normal-case tracking-normal text-muted-foreground/60">
                      {t("composer.countOf", {
                        active: activeMcp.length,
                        total: servers.filter((server) => server.enabled).length,
                      })}
                    </span>
                  </DropdownMenuLabel>
                  {servers.length === 0 ? (
                    <div className="px-2 pb-1.5 pt-0.5 text-xs leading-relaxed text-muted-foreground">
                      {t("composer.mcp.empty")}
                    </div>
                  ) : (
                    servers.map((server) => (
                      <DropdownMenuCheckboxItem
                        key={server.id}
                        checked={sessionMcp.includes(server.id)}
                        disabled={!server.enabled}
                        onCheckedChange={() => void toggleSessionMcp(server.id)}
                        title={
                          server.enabled
                            ? server.name
                            : t("composer.mcp.disabledInSettings", { name: server.name })
                        }
                      >
                        <span
                          className={cn(
                            "size-1.5 shrink-0 rounded-full",
                            server.status === "online" ? "bg-success" : "bg-muted-foreground/40",
                          )}
                        />
                        <span className="min-w-0 flex-1 truncate">{server.name}</span>
                        <span className="shrink-0 font-mono text-[0.75rem] text-muted-foreground/60">
                          {server.shortName}
                        </span>
                      </DropdownMenuCheckboxItem>
                    ))
                  )}
                  <DropdownMenuItem
                    onSelect={() => openPanel("mcp")}
                    className="text-xs text-muted-foreground"
                  >
                    <Settings2 className="size-3.5" />
                    {t("composer.mcp.manage")}
                  </DropdownMenuItem>
                  <DropdownMenuSeparator />
                  <DropdownMenuLabel className="flex items-center justify-between gap-2">
                    <span>
                      {activeProjectId
                        ? t("composer.skills.projectTitle")
                        : t("composer.skills.globalTitle")}
                    </span>
                    <span
                      data-testid="composer-skills-count"
                      className="font-mono normal-case tracking-normal text-muted-foreground/60"
                    >
                      {t("composer.countOf", {
                        active: enabledSkillCount,
                        total: chatSkills.length,
                      })}
                    </span>
                  </DropdownMenuLabel>
                  {skillsError ? (
                    <div className="mx-1 mb-1 rounded-md border border-destructive/30 bg-destructive/10 px-2 py-1 text-xs leading-relaxed text-destructive">
                      {skillsError}
                    </div>
                  ) : null}
                  {chatSkills.length === 0 ? (
                    <div className="px-2 pb-2 pt-1">
                      <p className="text-xs leading-relaxed text-muted-foreground">
                        {activeProjectId
                          ? t("composer.skills.projectEmpty")
                          : t("composer.skills.globalEmpty")}
                      </p>
                      <DropdownMenuItem
                        onSelect={() => {
                          if (activeProjectId) void openProjectSettings(activeProjectId);
                          else openPanel("settings");
                        }}
                        className="mt-1.5 justify-center text-xs font-medium text-primary focus:text-primary"
                      >
                        {activeProjectId
                          ? t("composer.skills.openProjectSettings")
                          : t("composer.skills.openSettings")}
                      </DropdownMenuItem>
                    </div>
                  ) : (
                    <div className="max-h-[16rem] overflow-y-auto py-0.5">
                      {chatSkills.map((skill) => {
                        const enabled = activeProjectId
                          ? projectSkillIds.has(skill.id)
                          : skill.enabled;
                        const scopeBadge =
                          skill.scope === "global"
                            ? { variant: "outline" as const, label: t("composer.scope.global") }
                            : skill.scope === "repo"
                              ? { variant: "muted" as const, label: t("composer.scope.repo") }
                              : { variant: "info" as const, label: t("composer.scope.project") };
                        return (
                          <div
                            key={skill.id}
                            className="flex items-start gap-2 rounded-md px-2 py-1.5 transition-colors hover:bg-accent/40"
                          >
                            <Sparkles className="mt-0.5 size-3.5 shrink-0 text-muted-foreground/50" />
                            <div className="min-w-0 flex-1">
                              <div className="flex flex-wrap items-center gap-1.5">
                                <span className="truncate text-sm font-medium text-foreground">
                                  {skill.name}
                                </span>
                                <Badge variant={scopeBadge.variant} size="xs">
                                  {scopeBadge.label}
                                </Badge>
                              </div>
                              <p className="mt-0.5 line-clamp-2 text-xs leading-relaxed text-muted-foreground">
                                {skill.description || t("composer.skills.noDescription")}
                              </p>
                            </div>
                            <Switch
                              checked={enabled}
                              onCheckedChange={(value) => {
                                setSkillsError(null);
                                const pending = activeProjectId
                                  ? toggleProjectSkill(activeProjectId, skill.id, value)
                                  : toggleGlobalSkill(skill.id, value);
                                void pending
                                  .then((toggled) => {
                                    if (!toggled) {
                                      setSkillsError(
                                        t("composer.skills.toggleError", { name: skill.name }),
                                      );
                                    }
                                  })
                                  .catch((error: unknown) => {
                                    setSkillsError(
                                      error instanceof Error ? error.message : String(error),
                                    );
                                  });
                              }}
                              aria-label={t("composer.skills.aria", { name: skill.name })}
                              className="mt-0.5"
                            />
                          </div>
                        );
                      })}
                    </div>
                  )}
                </DropdownMenuContent>
              </DropdownMenu>
            </div>

            <div className="ml-auto flex shrink-0 items-center gap-1">
              <DlpVaultPill sessionId={activeSessionId} projectId={activeProjectId} />
              <ContextUsage
                stats={activeSessionId ? contextStats : draftContextStats}
                loading={activeSessionId ? loadingMessages : draftContextLoading}
                streaming={streamingHere}
                hasSession={Boolean(activeSessionId)}
                onCompact={compactContext}
              />
              <Tooltip content={t("composer.attach.tooltip")}>
                <Button
                  variant="ghost"
                  size="icon-sm"
                  className="size-7"
                  onClick={() => void addAttachments()}
                  aria-label={t("composer.attach.label")}
                >
                  <Paperclip className="size-3.5" />
                </Button>
              </Tooltip>
              {streamingHere ? (
                <Tooltip content={t("composer.stop")}>
                  <Button
                    size="icon-sm"
                    variant="secondary"
                    className="size-7 rounded-lg"
                    onClick={() => void cancel()}
                    aria-label={t("composer.stop")}
                  >
                    <Square className="size-3.5 fill-current" />
                  </Button>
                </Tooltip>
              ) : (
                <Button
                  size="icon-sm"
                  className="size-7 rounded-lg"
                  onClick={submit}
                  disabled={!canSend}
                  aria-label={t("composer.send")}
                >
                  <ArrowUp className="size-4" />
                </Button>
              )}
            </div>
          </div>
        </div>

        {/* Only the empty new chat teaches the keys; a live conversation keeps
            the strip under the composer silent. */}
        {!activeSessionId && !draft.trim() ? (
          <div className="mt-1.5 flex items-center justify-between px-1 text-xs text-muted-foreground/40">
            <span className="flex items-center gap-1.5">
              <Kbd className="text-xs">Enter</Kbd>
              {t("composer.hint.send")}
              <span className="text-border">·</span>
              <Kbd className="text-xs">Shift Enter</Kbd>
              {t("composer.hint.newline")}
              <span className="hidden text-border sm:inline">·</span>
              <span className="hidden items-center gap-1 sm:inline">
                <Kbd className="text-xs">/</Kbd>
                {t("composer.hint.slashCommands")}
              </span>
            </span>
          </div>
        ) : null}
      </div>
    </div>
  );
}

function SlashIcon({ command }: { command: SlashCommand }) {
  if (command.name === "goal") return <Target className="size-3.5" />;
  if (command.name === "btw") return <MessageCircleQuestion className="size-3.5" />;
  if (command.kind === "skill") return <Brain className="size-3.5" />;
  return <Sparkles className="size-3.5" />;
}

/**
 * One row of the model picker.
 *
 * The provider mark is always visible, the family mark distinguishes
 * "deepseek" from "gpt" on the same gateway, the window badge is the real
 * reported window (or `—`), and the check mark belongs to the active model
 * only — it used to be drawn for every row, which made the list unreadable.
 */
function ModelRow({
  option,
  onSelect,
  showProvider = false,
}: {
  option: ModelOption;
  onSelect: () => void;
  showProvider?: boolean;
}) {
  const { t } = useT();
  return (
    <DropdownMenuItem
      onSelect={onSelect}
      title={`${option.connectionName}${option.isDefault ? ` · ${t("composer.model.default")}` : ""} · ${t("composer.model.window", { window: option.windowLabel })}`}
      className={cn("gap-2 font-mono text-xs", option.isActive && "bg-accent/60")}
    >
      <span className="flex size-3.5 shrink-0 items-center justify-center">
        {option.isActive ? <Check className="size-3.5 text-primary" /> : null}
      </span>
      {showProvider ? (
        <ProviderIcon id={option.iconId} className="size-4 text-foreground/75" />
      ) : null}
      <span className="min-w-0 flex-1">
        <span className="block truncate text-[0.8125rem] text-foreground/90">
          {option.modelId}
        </span>
        {showProvider ? (
          <span className="block truncate text-[0.75rem] text-muted-foreground/60">
            {option.connectionName}
          </span>
        ) : null}
      </span>
      {option.reasoning ? (
        <Brain
          className="size-3.5 shrink-0 text-muted-foreground/45"
          aria-label={t("composer.model.reasoning")}
        />
      ) : null}
      {option.vision ? (
        <Eye
          className="size-3.5 shrink-0 text-muted-foreground/45"
          aria-label={t("composer.model.vision")}
        />
      ) : null}
      <span
        className={cn(
          "shrink-0 rounded border border-border/70 px-1 text-[0.75rem] tabular-nums",
          option.windowSource === "default"
            ? "text-muted-foreground/40"
            : "text-muted-foreground/70",
        )}
      >
        {option.windowLabel}
      </span>
    </DropdownMenuItem>
  );
}

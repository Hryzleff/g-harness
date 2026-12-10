import {
  ArrowUp,
  Brain,
  Check,
  ChevronDown,
  Cpu,
  FileSpreadsheet,
  FileText,
  Hand,
  Image as ImageIcon,
  LockKeyhole,
  MessageCircleQuestion,
  Paperclip,
  Plus,
  Search,
  Settings2,
  ShieldCheck,
  Sparkles,
  Square,
  Target,
  X,
  Zap,
} from "lucide-react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { useEffect, useMemo, useRef, useState } from "react";
import { toast } from "sonner";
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
import { protocolMeta, protocolShort } from "@/lib/protocols";
import { useApp } from "@/lib/store";
import { ContextUsage } from "./context-usage";
import { THINKING_LEVELS, type SlashCommand } from "@/lib/types";
import { cn, formatBytes } from "@/lib/utils";

export function Composer() {
  const draft = useApp((state) => state.draft);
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
  const [slashIndex, setSlashIndex] = useState(0);
  const [slashDismissed, setSlashDismissed] = useState(false);
  const [dragging, setDragging] = useState(false);
  const [modelSearch, setModelSearch] = useState("");
  const [skillsError, setSkillsError] = useState<string | null>(null);
  const skillsRefreshKey = useRef<string | null>(null);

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
        toast.error("Перетаскивание недоступно", {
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
  const recentPairs = useMemo(() => {
    const seen = new Set<string>();
    const pairs: Array<{ connectionId: string; modelId: string }> = [];
    for (const item of sessions) {
      const key = `${item.connectionId}::${item.modelId}`;
      if (!item.connectionId || !item.modelId || seen.has(key)) continue;
      seen.add(key);
      pairs.push({ connectionId: item.connectionId, modelId: item.modelId });
      if (pairs.length >= 5) break;
    }
    return pairs;
  }, [sessions]);
  const modelQuery = modelSearch.trim().toLowerCase();
  const visibleConnections = modelConnections
    .map((connection) => ({
      connection,
      models: connection.models.filter(
        (model) =>
          !modelQuery ||
          model.toLowerCase().includes(modelQuery) ||
          connection.name.toLowerCase().includes(modelQuery),
      ),
    }))
    .filter((entry) => entry.models.length > 0);
  // Only the visible chat decides whether the composer is blocked: a background
  // session streaming on its own must not freeze this input.
  //
  // The selector returns a scalar, never `state.isSessionBusy` itself: a stable
  // function reference never changes, so zustand would keep this component from
  // re-rendering and the stop button would stay "Остановить ответ" after Stop.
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

  const mcpPills = useMemo(
    () => servers.filter((server) => server.enabled && sessionMcp.includes(server.id)),
    [servers, sessionMcp],
  );
  const visiblePills = mcpPills.slice(0, 3);
  const hiddenPills = mcpPills.slice(3);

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

  const submit = () => {
    if (!draft.trim() || busy) return;
    void send();
  };

  const applySlash = (command: SlashCommand) => {
    setDraft(`/${command.name} `);
    setSlashDismissed(false);
    window.setTimeout(() => textareaRef.current?.focus(), 0);
  };

  return (
    <div className="shrink-0 px-6 pb-4 pt-2">
      <div className="mx-auto w-full max-w-[58rem]">
        <div className="relative rounded-xl border border-border bg-card shadow-[0_16px_40px_-24px_rgba(0,0,0,0.35)] backdrop-blur transition-colors focus-within:border-ring/50 dark:shadow-[0_18px_50px_-28px_rgba(0,0,0,0.95)]">
          {dragging ? (
            <div className="pointer-events-none absolute inset-0 z-40 flex items-center justify-center rounded-xl border-2 border-dashed border-primary/35 bg-background/85 backdrop-blur-[1px]">
              <div className="flex items-center gap-2 rounded-lg border border-border bg-card px-3 py-2 text-sm font-medium text-foreground shadow-sm">
                <Paperclip className="size-4 text-muted-foreground" />
                Отпустите файлы, чтобы приложить
              </div>
            </div>
          ) : null}
          {slashOpen ? (
            <div className="absolute inset-x-2 bottom-[calc(100%+6px)] z-30 overflow-hidden rounded-lg border border-border bg-popover text-popover-foreground shadow-[0_20px_50px_-24px_rgba(0,0,0,0.55)]">
              <div className="flex items-center justify-between border-b border-border/70 px-2.5 py-1.5">
                <span className="text-xs font-medium uppercase tracking-[0.1em] text-muted-foreground/70">
                  Слэш-команды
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
                          ? "харнесс"
                          : command.source === "Global"
                            ? "global"
                            : "проект"}
                      </Badge>
                    </button>
                  );
                })}
              </div>
              <div className="flex items-center gap-1 border-t border-border/70 px-2.5 py-1 text-xs text-muted-foreground/55">
                <Kbd className="text-xs">↑ ↓</Kbd>
                выбрать
                <Kbd className="text-xs">Enter</Kbd>
                вставить
                <Kbd className="text-xs">Esc</Kbd>
                закрыть
                <span className="ml-auto font-mono">pi prompt templates</span>
              </div>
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
                    className="group flex items-center gap-1.5 rounded-md border border-border/70 bg-background/40 py-0 pl-2 pr-0.5 text-xs text-muted-foreground"
                  >
                    <Icon className="size-3.5 text-muted-foreground/70" />
                    <span className="max-w-[190px] truncate text-foreground/80">{file.name}</span>
                    {file.size ? (
                      <span className="font-mono text-xs text-muted-foreground/50">
                        {formatBytes(file.size)}
                      </span>
                    ) : null}
                    <button
                      type="button"
                      onClick={() => removeAttachment(file.path)}
                      className="flex size-8 items-center justify-center rounded text-muted-foreground/50 hover:bg-accent hover:text-foreground"
                      aria-label="Убрать вложение"
                    >
                      <X className="size-4" />
                    </button>
                  </div>
                );
              })}
            </div>
          ) : null}

          <textarea
            id="composer-input"
            ref={textareaRef}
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
              if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
                event.preventDefault();
                submit();
              }
            }}
            placeholder={
              activeSessionId
                ? "Продолжите диалог или приложите выгрузку…"
                : "Спросите о данных, соберите SQL или приложите выгрузку…"
            }
            className="block max-h-[200px] min-h-[54px] w-full resize-none bg-transparent px-3.5 pb-1 pt-3 text-[0.9375rem] leading-[1.7] text-foreground outline-none placeholder:text-muted-foreground/55"
          />

          <div className="flex items-center justify-between gap-2 px-2 pb-2 pt-1">
            <div className="flex min-w-0 items-center gap-1.5">
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <button
                    type="button"
                    className="flex h-8 max-w-[17.5rem] shrink-0 items-center gap-1 rounded-md px-2 text-xs text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
                  >
                    <Cpu className="size-4 shrink-0 text-muted-foreground/60" />
                    <span className="truncate">
                      {activeConnection?.name ?? "Модель"} / {activeModel || "—"}
                    </span>
                    <Badge variant="outline" size="xs" className="shrink-0 font-mono text-xs uppercase">
                      {thinkingLevel}
                    </Badge>
                    <ChevronDown className="size-4 shrink-0 opacity-60" />
                  </button>
                </DropdownMenuTrigger>
                <DropdownMenuContent side="top" align="start" sideOffset={8} className="w-[360px]">
                  <div className="p-1.5">
                    <div className="relative">
                      <Search className="pointer-events-none absolute left-2 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground/50" />
                      <input
                        autoFocus
                        value={modelSearch}
                        onChange={(event) => setModelSearch(event.target.value)}
                        placeholder="Поиск моделей"
                        className="h-8 w-full rounded-md border border-border bg-background/40 pl-8 pr-2 text-xs text-foreground outline-none placeholder:text-muted-foreground/50 focus:border-ring/60"
                      />
                    </div>
                  </div>
                  {recentPairs.length > 0 && !modelQuery ? (
                    <>
                      <DropdownMenuLabel>Недавние</DropdownMenuLabel>
                      {recentPairs.map((pair) => {
                        const connection = modelConnections.find(
                          (item) => item.id === pair.connectionId,
                        );
                        if (!connection || !connection.models.includes(pair.modelId)) return null;
                        const selected =
                          connection.id === activeConnection?.id && pair.modelId === activeModel;
                        return (
                          <DropdownMenuItem
                            key={`recent-${pair.connectionId}-${pair.modelId}`}
                            onSelect={() => void setModel(pair.connectionId, pair.modelId)}
                          >
                            <Check
                              className={cn(
                                "size-3.5",
                                selected ? "text-primary" : "text-transparent",
                              )}
                            />
                            <span className="min-w-0 flex-1 truncate font-mono text-xs">
                              {pair.modelId}
                            </span>
                            <span className="max-w-[110px] truncate text-xs text-muted-foreground">
                              {connection.name}
                            </span>
                          </DropdownMenuItem>
                        );
                      })}
                      <DropdownMenuSeparator />
                    </>
                  ) : null}
                  {visibleConnections.map(({ connection, models }) => (
                    <div key={connection.id} className="pb-1">
                      <DropdownMenuLabel className="flex items-center gap-1.5">
                        <span className="truncate">{connection.name}</span>
                        <Badge
                          variant="outline"
                          size="xs"
                          className={cn("font-mono", protocolMeta(connection.protocol).tone)}
                        >
                          {protocolShort(connection.protocol)}
                        </Badge>
                      </DropdownMenuLabel>
                      {models.map((model) => {
                        const selected =
                          connection.id === activeConnection?.id && model === activeModel;
                        return (
                          <DropdownMenuItem
                            key={`${connection.id}-${model}`}
                            onSelect={() => void setModel(connection.id, model)}
                            className={cn("font-mono text-xs", selected && "bg-accent/60")}
                          >
                            <Check
                              className={cn(
                                "size-3.5",
                                selected ? "text-primary" : "text-transparent",
                              )}
                            />
                            <span className="min-w-0 flex-1 truncate">{model}</span>
                            {connection.defaultModelId === model ? (
                              <span className="text-xs text-warning/80">default</span>
                            ) : null}
                          </DropdownMenuItem>
                        );
                      })}
                    </div>
                  ))}
                  {visibleConnections.length === 0 ? (
                    <div className="px-2 py-4 text-center text-xs text-muted-foreground">
                      Модели не найдены.
                    </div>
                  ) : null}
                  <DropdownMenuSeparator />
                  <DropdownMenuItem onSelect={() => openPanel("settings")}>
                    <Settings2 className="size-3.5" />
                    Настроить подключения
                  </DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>

              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <button
                    type="button"
                    className="flex h-8 shrink-0 items-center gap-1 rounded-md px-2 text-xs text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
                  >
                    <Brain className="size-4 text-muted-foreground/60" />
                    Thinking: {thinkingLevel}
                  </button>
                </DropdownMenuTrigger>
                <DropdownMenuContent side="top" align="start" sideOffset={8} className="w-[190px]">
                  <DropdownMenuLabel>Уровень рассуждений</DropdownMenuLabel>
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
                    className="flex h-8 shrink-0 items-center gap-1 rounded-md px-2 text-xs text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
                  >
                    {executionMode === "readonly" ? (
                      <LockKeyhole className="size-4 text-muted-foreground" />
                    ) : executionMode === "manual" ? (
                      <Hand className="size-4 text-warning/70" />
                    ) : executionMode === "auto" ? (
                      <Zap className="size-4 text-success/80" />
                    ) : (
                      <ShieldCheck className="size-4 text-info/80" />
                    )}
                    {executionMode}
                  </button>
                </DropdownMenuTrigger>
                <DropdownMenuContent side="top" align="start" sideOffset={8} className="w-[280px]">
                  <DropdownMenuLabel>Режим выполнения</DropdownMenuLabel>
                  {[
                    {
                      id: "readonly" as const,
                      label: "Readonly",
                      description: "Только чтение: read, grep, find, ls. Запись и bash отключены.",
                      icon: <LockKeyhole className="size-3.5" />,
                    },
                    {
                      id: "manual" as const,
                      label: "Manual",
                      description: "Подтверждать каждый вызов инструмента.",
                      icon: <Hand className="size-3.5" />,
                    },
                    {
                      id: "smart" as const,
                      label: "Smart",
                      description: "Read-only built-in tools автоматически, остальные — с подтверждением.",
                      icon: <ShieldCheck className="size-3.5" />,
                    },
                    {
                      id: "auto" as const,
                      label: "Auto",
                      description: "Все разрешённые инструменты выполняются без подтверждения.",
                      icon: <Zap className="size-3.5" />,
                    },
                  ].map((mode) => (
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

              <div className="flex min-w-0 items-center gap-1 overflow-hidden">
                {visiblePills.map((server) => (
                  <Tooltip key={server.id} content={`${server.name} · отключить для этого чата`}>
                    <button
                      type="button"
                      onClick={() => void toggleSessionMcp(server.id)}
                      className="group flex h-8 shrink-0 items-center gap-1.5 rounded-full border border-border/80 bg-background/35 pl-2.5 pr-2 text-xs transition-colors hover:border-primary/30"
                    >
                      <span
                        className={cn(
                          "size-1.5 rounded-full",
                          server.status === "online" ? "bg-success" : "bg-muted-foreground/40",
                        )}
                      />
                      <span className="font-mono uppercase tracking-[0.05em] text-muted-foreground group-hover:text-foreground">
                        {server.shortName}
                      </span>
                      <X className="size-3.5 text-muted-foreground/40 group-hover:text-muted-foreground" />
                    </button>
                  </Tooltip>
                ))}

                {hiddenPills.length > 0 ? (
                  <DropdownMenu>
                    <DropdownMenuTrigger asChild>
                      <button
                        type="button"
                        className="flex h-8 shrink-0 items-center rounded-full border border-border/80 px-2.5 font-mono text-xs text-muted-foreground hover:text-foreground"
                      >
                        +{hiddenPills.length}
                      </button>
                    </DropdownMenuTrigger>
                    <DropdownMenuContent side="top" align="start" sideOffset={8} className="w-[260px]">
                      <DropdownMenuLabel>Активные MCP чата</DropdownMenuLabel>
                      {mcpPills.map((server) => (
                        <DropdownMenuCheckboxItem
                          key={server.id}
                          checked
                          onCheckedChange={() => void toggleSessionMcp(server.id)}
                        >
                          {server.name}
                        </DropdownMenuCheckboxItem>
                      ))}
                    </DropdownMenuContent>
                  </DropdownMenu>
                ) : null}

                {mcpPills.length === 0 ? (
                  <button
                    type="button"
                    onClick={() => openPanel("mcp")}
                    className="flex h-8 items-center gap-1.5 rounded-full border border-dashed border-border px-3 text-xs text-muted-foreground/70 transition-colors hover:border-primary/30 hover:text-foreground"
                  >
                    <Plus className="size-3.5" />
                    MCP
                  </button>
                ) : (
                  <Tooltip content="Добавить MCP-коннектор">
                    <button
                      type="button"
                      onClick={() => openPanel("mcp")}
                      className="flex size-8 shrink-0 items-center justify-center rounded-full text-muted-foreground/50 transition-colors hover:bg-accent hover:text-foreground"
                    >
                      <Plus className="size-4" />
                    </button>
                  </Tooltip>
                )}
              </div>

              <span className="h-3 w-px shrink-0 bg-border" />

              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <button
                    type="button"
                    title={activeProjectId ? "Скиллы проекта" : "Глобальные скиллы"}
                    aria-label={`Скиллы: ${enabledSkillCount} активных`}
                    className="flex h-8 shrink-0 items-center gap-1 rounded-full border border-border/80 bg-background/35 px-2 text-xs text-muted-foreground transition-colors hover:border-primary/30 hover:text-foreground"
                  >
                    <Sparkles className="size-4 text-muted-foreground/60" />
                    <span className="font-mono">{enabledSkillCount}</span>
                  </button>
                </DropdownMenuTrigger>
                <DropdownMenuContent side="top" align="start" sideOffset={8} className="w-[22rem]">
                  <DropdownMenuLabel className="flex items-center justify-between gap-2">
                    <span>{activeProjectId ? "Скиллы проекта" : "Глобальные скиллы"}</span>
                    <span className="font-mono normal-case tracking-normal text-muted-foreground/60">
                      {enabledSkillCount} из {chatSkills.length}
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
                          ? "В этом проекте нет доступных скиллов."
                          : "Глобальные скиллы не настроены."}
                      </p>
                      <DropdownMenuItem
                        onSelect={() => {
                          if (activeProjectId) void openProjectSettings(activeProjectId);
                          else openPanel("settings");
                        }}
                        className="mt-1.5 justify-center text-xs font-medium text-primary focus:text-primary"
                      >
                        {activeProjectId ? "Открыть настройки проекта" : "Открыть настройки"}
                      </DropdownMenuItem>
                    </div>
                  ) : (
                    <div className="max-h-[20rem] overflow-y-auto py-0.5">
                      {chatSkills.map((skill) => {
                        const enabled = activeProjectId
                          ? projectSkillIds.has(skill.id)
                          : skill.enabled;
                        const scopeBadge =
                          skill.scope === "global"
                            ? { variant: "outline" as const, label: "Global" }
                            : skill.scope === "repo"
                              ? { variant: "muted" as const, label: "Repo" }
                              : { variant: "info" as const, label: "Project" };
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
                                {skill.description || "Без описания"}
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
                                        `Не удалось переключить скилл «${skill.name}»`,
                                      );
                                    }
                                  })
                                  .catch((error: unknown) => {
                                    setSkillsError(
                                      error instanceof Error ? error.message : String(error),
                                    );
                                  });
                              }}
                              aria-label={`Скилл ${skill.name}`}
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

            <div className="flex shrink-0 items-center gap-0.5">
              <ContextUsage
                stats={activeSessionId ? contextStats : draftContextStats}
                loading={activeSessionId ? loadingMessages : draftContextLoading}
                streaming={streamingHere}
                onCompact={compactContext}
              />
              <Tooltip content="Прикрепить файл · изображения: png, jpg, webp, gif · документы: csv, xlsx, sql, json, txt, md">
                <Button
                  variant="ghost"
                  size="icon-sm"
                  onClick={() => void addAttachments()}
                  aria-label="Прикрепить файл"
                >
                  <Paperclip className="size-3.5" />
                </Button>
              </Tooltip>
              {streamingHere ? (
                <Tooltip content="Остановить ответ">
                  <Button
                    size="icon"
                    variant="secondary"
                    className="size-9 rounded-md"
                    onClick={() => void cancel()}
                    aria-label="Остановить ответ"
                  >
                    <Square className="size-4 fill-current" />
                  </Button>
                </Tooltip>
              ) : (
                <Button
                  size="icon"
                  className="size-9 rounded-md"
                  onClick={submit}
                  disabled={!draft.trim() || busy}
                  aria-label="Отправить"
                >
                  <ArrowUp className="size-4" />
                </Button>
              )}
            </div>
          </div>
        </div>

        <div className="mt-1.5 flex items-center justify-between px-1 text-xs text-muted-foreground/50">
          <span className="flex items-center gap-1.5">
            <Kbd className="text-xs">Enter</Kbd>
            отправить
            <span className="text-border">·</span>
            <Kbd className="text-xs">Shift Enter</Kbd>
            перенос строки
            <span className="hidden text-border sm:inline">·</span>
            <span className="hidden items-center gap-1 sm:inline">
              <Kbd className="text-xs">/</Kbd>
              слэш-команды
            </span>
          </span>
        </div>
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

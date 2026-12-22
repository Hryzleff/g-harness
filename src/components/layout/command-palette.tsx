import * as DialogPrimitive from "@radix-ui/react-dialog";
import {
  ClipboardList,
  Download,
  Folder,
  Globe,
  MessageSquare,
  Plus,
  Search,
  Settings,
  Sparkles,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { isMacPlatform } from "@/components/layout/titlebar";
import * as api from "@/lib/api";
import {
  filterNamedItems,
  parseSnippet,
} from "@/lib/command-palette";
import { useT } from "@/lib/i18n";
import { useApp } from "@/lib/store";
import type { SearchHit } from "@/lib/types";
import { cn } from "@/lib/utils";

type Entry =
  | {
      key: string;
      group: "actions" | "chats" | "projects" | "skills" | "messages";
      onSelect: () => void;
      title: string;
      subtitle?: string;
      snippet?: string;
      badge?: string;
    };

export function CommandPalette() {
  const { t } = useT();
  const open = useApp((state) => state.commandPaletteOpen);
  const closePalette = useApp((state) => state.closeCommandPalette);
  const sessions = useApp((state) => state.sessions);
  const projects = useApp((state) => state.projects);
  const skills = useApp((state) => state.skills);
  const activeSessionId = useApp((state) => state.activeSessionId);
  const selectSession = useApp((state) => state.selectSession);
  const jumpToMessage = useApp((state) => state.jumpToMessage);
  const selectProject = useApp((state) => state.selectProject);
  const newChat = useApp((state) => state.newChat);
  const openPanel = useApp((state) => state.openPanel);
  const openSettingsSection = useApp((state) => state.openSettingsSection);
  const openExportChat = useApp((state) => state.openExportChat);
  const openPreviewDrawer = useApp((state) => state.openPreviewDrawer);
  const setDraft = useApp((state) => state.setDraft);

  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<SearchHit[]>([]);
  const [searching, setSearching] = useState(false);
  const [selectedIndex, setSelectedIndex] = useState(0);
  const reqCounter = useRef(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const isMac = isMacPlatform();

  useEffect(() => {
    if (!open) {
      setQuery("");
      setHits([]);
      setSearching(false);
      setSelectedIndex(0);
      return;
    }
    const frame = requestAnimationFrame(() => inputRef.current?.focus());
    return () => cancelAnimationFrame(frame);
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const trimmed = query.trim();
    if (trimmed.length < 2) {
      reqCounter.current += 1;
      setHits([]);
      setSearching(false);
      return;
    }
    const seq = ++reqCounter.current;
    setSearching(true);
    const timer = window.setTimeout(() => {
      void api
        .searchMessages(trimmed, undefined, 20)
        .then((res) => {
          if (reqCounter.current === seq) {
            setHits(res);
          }
        })
        .catch(() => {
          if (reqCounter.current === seq) {
            setHits([]);
          }
        })
        .finally(() => {
          if (reqCounter.current === seq) {
            setSearching(false);
          }
        });
    }, 150);
    return () => window.clearTimeout(timer);
  }, [open, query]);

  const entries = useMemo<Entry[]>(() => {
    const actions: Entry[] = [
      {
        key: "act-new-chat",
        group: "actions",
        title: t("palette.actionNewChat"),
        onSelect: () => {
          closePalette();
          newChat();
        },
      },
      {
        key: "act-settings",
        group: "actions",
        title: t("palette.actionSettings"),
        onSelect: () => {
          closePalette();
          openPanel("settings");
        },
      },
      {
        key: "act-preview",
        group: "actions",
        title: t("preview.toggleTooltip"),
        onSelect: () => {
          closePalette();
          openPreviewDrawer();
        },
      },
      {
        key: "act-audit",
        group: "actions",
        title: t("palette.actionAudit"),
        onSelect: () => {
          closePalette();
          openSettingsSection("audit");
        },
      },
    ];
    if (activeSessionId) {
      actions.push({
        key: "act-export-chat",
        group: "actions",
        title: t("palette.actionExportChat"),
        onSelect: () => {
          closePalette();
          openExportChat(activeSessionId);
        },
      });
    }

    const matchedActions = filterNamedItems(actions, query, (item) => item.title, 5);
    const matchedChats = filterNamedItems(sessions, query, (item) => item.title, 6).map<Entry>(
      (session) => ({
        key: `chat-${session.id}`,
        group: "chats",
        title: session.title,
        subtitle: session.preview || undefined,
        onSelect: () => {
          closePalette();
          void selectSession(session.id);
        },
      }),
    );
    const matchedProjects = filterNamedItems(projects, query, (item) => item.name, 5).map<Entry>(
      (project) => ({
        key: `proj-${project.id}`,
        group: "projects",
        title: project.name,
        subtitle: project.description || undefined,
        onSelect: () => {
          closePalette();
          void selectProject(project.id);
        },
      }),
    );
    const matchedSkills = filterNamedItems(
      skills,
      query,
      (item) => `${item.name} ${item.slug} ${item.description}`,
      4,
    ).map<Entry>((skill) => ({
      key: `skill-${skill.id}`,
      group: "skills",
      title: `/${skill.slug}`,
      subtitle: skill.description || skill.name,
      onSelect: () => {
        closePalette();
        setDraft(`/${skill.slug} `);
        requestAnimationFrame(() => {
          document.getElementById("composer-input")?.focus();
        });
      },
    }));
    const matchedMessages = hits.map<Entry>((hit) => ({
      key: `msg-${hit.messageId}`,
      group: "messages",
      title: hit.sessionTitle,
      snippet: hit.snippet,
      badge: hit.role,
      onSelect: () => {
        closePalette();
        void jumpToMessage(hit.sessionId, hit.messageId);
      },
    }));

    return [
      ...matchedActions,
      ...matchedChats,
      ...matchedProjects,
      ...matchedSkills,
      ...matchedMessages,
    ];
  }, [
    activeSessionId,
    closePalette,
    hits,
    jumpToMessage,
    newChat,
    openExportChat,
    openPanel,
    openPreviewDrawer,
    openSettingsSection,
    projects,
    query,
    selectProject,
    selectSession,
    sessions,
    setDraft,
    skills,
    t,
  ]);

  useEffect(() => {
    setSelectedIndex((current) => {
      if (entries.length === 0) return 0;
      return Math.min(current, entries.length - 1);
    });
  }, [entries.length]);

  useEffect(() => {
    if (!open) return;
    const item = listRef.current?.querySelector<HTMLElement>(
      `[data-palette-index="${selectedIndex}"]`,
    );
    item?.scrollIntoView({ block: "nearest" });
  }, [open, selectedIndex]);

  const handleKeyDown = (event: React.KeyboardEvent) => {
    if (event.key === "ArrowDown") {
      event.preventDefault();
      if (entries.length > 0) {
        setSelectedIndex((current) => (current + 1) % entries.length);
      }
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      if (entries.length > 0) {
        setSelectedIndex((current) => (current - 1 + entries.length) % entries.length);
      }
    } else if (event.key === "Enter") {
      const active = entries[selectedIndex];
      if (active) {
        event.preventDefault();
        active.onSelect();
      }
    }
  };

  const groupLabel = (group: Entry["group"]) => {
    switch (group) {
      case "actions":
        return t("palette.groupActions");
      case "chats":
        return t("palette.groupChats");
      case "projects":
        return t("palette.groupProjects");
      case "skills":
        return t("palette.groupSkills");
      case "messages":
        return t("palette.groupMessages");
    }
  };

  const entryIcon = (entry: Entry) => {
    if (entry.key === "act-new-chat") return <Plus className="size-3.5" />;
    if (entry.key === "act-settings") return <Settings className="size-3.5" />;
    if (entry.key === "act-preview") return <Globe className="size-3.5" />;
    if (entry.key === "act-audit") return <ClipboardList className="size-3.5" />;
    if (entry.key === "act-export-chat") return <Download className="size-3.5" />;
    if (entry.group === "projects") return <Folder className="size-3.5" />;
    if (entry.group === "skills") return <Sparkles className="size-3.5" />;
    return <MessageSquare className="size-3.5" />;
  };

  return (
    <DialogPrimitive.Root open={open} onOpenChange={(next) => !next && closePalette()}>
      <DialogPrimitive.Portal>
        <DialogPrimitive.Overlay className="fixed inset-0 z-[95] bg-black/50 backdrop-blur-[1.5px] animate-fade-in" />
        <DialogPrimitive.Content
          aria-describedby={undefined}
          onKeyDown={handleKeyDown}
          className="fixed left-1/2 top-[12%] z-[96] flex max-h-[72vh] w-[min(92vw,38rem)] -translate-x-1/2 flex-col overflow-hidden rounded-xl border border-border bg-card shadow-2xl shadow-black/35 outline-none animate-pop-in"
        >
          <DialogPrimitive.Title className="sr-only">
            {t("palette.placeholder")}
          </DialogPrimitive.Title>
          <div className="flex items-center gap-2.5 border-b border-border/60 px-3.5 py-2.5">
            <Search className="size-4 shrink-0 text-muted-foreground/70" />
            <input
              ref={inputRef}
              value={query}
              onChange={(event) => {
                setQuery(event.target.value);
                setSelectedIndex(0);
              }}
              placeholder={t("palette.placeholder")}
              className="w-full bg-transparent text-sm text-foreground outline-none placeholder:text-muted-foreground/60"
            />
            {searching ? (
              <span className="size-2 shrink-0 animate-pulse rounded-full bg-primary" />
            ) : null}
          </div>

          <div ref={listRef} className="min-h-0 flex-1 overflow-y-auto p-2">
            {entries.length === 0 ? (
              <div className="py-10 text-center text-[0.8125rem] text-muted-foreground/70">
                {t("palette.empty")}
              </div>
            ) : (
              entries.map((entry, idx) => {
                const showGroupHeader = idx === 0 || entries[idx - 1]?.group !== entry.group;
                const active = idx === selectedIndex;
                return (
                  <div key={entry.key}>
                    {showGroupHeader ? (
                      <div className="px-2.5 pb-1 pt-2 text-xs font-medium uppercase tracking-[0.08em] text-muted-foreground/55 first:pt-1">
                        {groupLabel(entry.group)}
                      </div>
                    ) : null}
                    <button
                      type="button"
                      data-palette-index={idx}
                      onMouseEnter={() => setSelectedIndex(idx)}
                      onClick={entry.onSelect}
                      className={cn(
                        "flex w-full items-start gap-2.5 rounded-lg px-2.5 py-2 text-left transition-colors",
                        active
                          ? "bg-accent text-accent-foreground"
                          : "text-foreground/85 hover:bg-accent/50",
                      )}
                    >
                      <span className="mt-0.5 shrink-0 text-muted-foreground/75">
                        {entryIcon(entry)}
                      </span>
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center gap-2">
                          <span className="truncate text-sm font-medium">{entry.title}</span>
                          {entry.badge ? (
                            <span className="shrink-0 rounded border border-border/60 px-1.5 font-mono text-xs text-muted-foreground/70">
                              {entry.badge}
                            </span>
                          ) : null}
                        </div>
                        {entry.snippet ? (
                          <div className="mt-0.5 line-clamp-2 text-xs text-muted-foreground">
                            {parseSnippet(entry.snippet).map((seg, i) =>
                              seg.highlight ? (
                                <mark
                                  key={i}
                                  className="rounded bg-primary/20 px-0.5 text-foreground"
                                >
                                  {seg.text}
                                </mark>
                              ) : (
                                <span key={i}>{seg.text}</span>
                              ),
                            )}
                          </div>
                        ) : entry.subtitle ? (
                          <div className="truncate text-xs text-muted-foreground/75">
                            {entry.subtitle}
                          </div>
                        ) : null}
                      </div>
                    </button>
                  </div>
                );
              })
            )}
          </div>

          <div className="flex items-center justify-between border-t border-border/60 bg-muted/20 px-3.5 py-2 text-xs text-muted-foreground/70">
            <div className="flex items-center gap-3">
              <span>↑↓ {t("palette.hintNavigate")}</span>
              <span>↵ {t("palette.hintSelect")}</span>
              <span>Esc {t("palette.hintClose")}</span>
            </div>
            <span className="font-mono">{isMac ? "⌘K" : "Ctrl+K"}</span>
          </div>
        </DialogPrimitive.Content>
      </DialogPrimitive.Portal>
    </DialogPrimitive.Root>
  );
}

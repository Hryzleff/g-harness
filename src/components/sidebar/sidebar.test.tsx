// @vitest-environment happy-dom

import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { setLocale } from "@/lib/i18n";
import { emptyRun } from "@/lib/session-runs";
import { useApp } from "@/lib/store";
import type { McpServer, Project, Session } from "@/lib/types";
import { Sidebar } from "./sidebar";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

function makeProject(id: string, name: string): Project {
  return {
    id,
    name,
    description: "",
    folders: [],
    mcpIds: [],
    enabledSkillIds: [],
    rulesMarkdown: "",
    rulesTokenBudget: 0,
    customizationsTokenBudget: 0,
    inheritGlobalRules: true,
    disabledRuleFiles: [],
    defaultConnectionId: null,
    defaultModelId: null,
    defaultThinkingLevel: null,
    defaultExecutionMode: null,
    builtinOverrides: {},
    sortOrder: 0,
    chatCount: 1,
    createdAt: "2026-12-15T00:00:00Z",
    updatedAt: "2026-12-15T00:00:00Z",
  };
}

function makeSession(overrides: Partial<Session> = {}): Session {
  return {
    id: "ses-1",
    title: "Pinned chat",
    connectionId: "conn-1",
    modelId: "gpt-4.1",
    thinkingLevel: "medium",
    executionMode: "smart",
    pinned: false,
    preview: "hello",
    mcpIds: [],
    messageCount: 2,
    projectId: "prj-1",
    goal: null,
    createdAt: "2026-12-15T00:00:00Z",
    updatedAt: "2026-12-15T00:00:00Z",
    ...overrides,
  };
}

describe("Sidebar logic", () => {
  let container: HTMLDivElement;
  let root: Root;
  const initialState = useApp.getState();

  beforeEach(() => {
    setLocale("en");
    container = document.createElement("div");
    document.body.appendChild(container);
    root = createRoot(container);
  });

  afterEach(() => {
    act(() => {
      root.unmount();
    });
    container.remove();
    useApp.setState(initialState, true);
    vi.restoreAllMocks();
  });

  it("does not show bogus 'Nothing found' under pinned-only project chats, and shows it for unmatched search", () => {
    const project = makeProject("prj-1", "Core");
    const pinnedChat = makeSession({ id: "s-pin", title: "Release checklist", pinned: true });

    useApp.setState({
      projects: [project],
      sessions: [pinnedChat],
      servers: [],
      activeProjectId: "prj-1",
      activeSessionId: "s-pin",
      search: "",
      filterMcp: null,
    });

    act(() => {
      root.render(<Sidebar />);
    });

    expect(container.textContent).toContain("Release checklist");
    expect(container.textContent).not.toContain("Nothing found.");
    expect(container.textContent).not.toContain("No chats in this project yet.");
    // Sidebar inline filter must not carry the lying Ctrl K palette badge.
    expect(container.querySelector("#chat-search")?.parentElement?.textContent).not.toContain("K");

    act(() => {
      useApp.setState({ search: "nonexistent-term" });
    });

    expect(container.textContent).toContain("Nothing found.");
    expect(container.textContent).not.toContain("No chats in this project yet.");
  });

  it("keeps active MCP filter visible and resettable outside projects", () => {
    const setFilterMcp = vi.fn();
    const server: McpServer = {
      id: "mcp-1",
      name: "Postgres",
      shortName: "pg",
      description: "",
      transport: "stdio",
      endpoint: "node pg.js",
      exposure: "direct",
      tools: [],
      args: [],
      enabled: true,
      requiresKey: false,
      status: "online",
    };
    const standalone = makeSession({
      id: "s-alone",
      title: "Quick question",
      projectId: null,
      mcpIds: [],
    });

    useApp.setState({
      projects: [],
      sessions: [standalone],
      servers: [server],
      activeProjectId: null,
      activeSessionId: null,
      search: "",
      filterMcp: "mcp-1",
      setFilterMcp,
    });

    act(() => {
      root.render(<Sidebar />);
    });

    expect(container.textContent).toContain("pg");
    expect(container.textContent).toContain("Nothing found.");
    const resetBtn = Array.from(container.querySelectorAll("button")).find(
      (btn) => btn.textContent?.trim() === "reset",
    );
    expect(resetBtn).toBeDefined();
    act(() => {
      resetBtn?.click();
    });
    expect(setFilterMcp).toHaveBeenCalledWith(null);
  });

  it("renders sidebar auto-updater actions across available, downloading, ready, and busy states", () => {
    const installAppUpdate = vi.fn().mockResolvedValue(undefined);
    const restartToApplyUpdate = vi.fn().mockResolvedValue(undefined);
    const baseUpdate = {
      status: "idle" as const,
      currentVersion: "0.2.0",
      version: null,
      notes: null,
      pubDate: null,
      downloaded: 0,
      total: null,
      percent: null,
      error: null,
    };

    useApp.setState({
      appUpdate: baseUpdate,
      runStates: {},
      installAppUpdate,
      restartToApplyUpdate,
    });

    act(() => {
      root.render(<Sidebar />);
    });
    expect(container.querySelector('[data-testid="sidebar-update-available"]')).toBeNull();
    expect(container.querySelector('[data-testid="sidebar-update-progress"]')).toBeNull();
    expect(container.querySelector('[data-testid="sidebar-update-restart"]')).toBeNull();

    // Available -> clickable when idle.
    act(() => {
      useApp.setState({
        appUpdate: { ...baseUpdate, status: "available", version: "0.3.0" },
      });
    });
    const availableBtn = container.querySelector<HTMLButtonElement>(
      '[data-testid="sidebar-update-available"]',
    );
    expect(availableBtn).not.toBeNull();
    expect(availableBtn?.textContent).toContain("Update to v0.3.0");
    expect(availableBtn?.disabled).toBe(false);
    act(() => {
      availableBtn?.click();
    });
    expect(installAppUpdate).toHaveBeenCalledTimes(1);

    // Busy session disables clicking.
    act(() => {
      useApp.setState({
        runStates: { "ses-1": { ...emptyRun(), status: "streaming", active: true } },
      });
    });
    expect(
      container.querySelector<HTMLButtonElement>('[data-testid="sidebar-update-available"]')
        ?.disabled,
    ).toBe(true);

    // Downloading shows percentage progress.
    act(() => {
      useApp.setState({
        runStates: {},
        appUpdate: {
          ...baseUpdate,
          status: "downloading",
          version: "0.3.0",
          downloaded: 420,
          total: 1000,
          percent: 42,
        },
      });
    });
    const progressEl = container.querySelector('[data-testid="sidebar-update-progress"]');
    expect(progressEl).not.toBeNull();
    expect(progressEl?.textContent).toContain("42%");

    // Ready shows restart action and invokes restartToApplyUpdate.
    act(() => {
      useApp.setState({
        appUpdate: { ...baseUpdate, status: "ready", version: "0.3.0", percent: 100 },
      });
    });
    const restartBtn = container.querySelector<HTMLButtonElement>(
      '[data-testid="sidebar-update-restart"]',
    );
    expect(restartBtn).not.toBeNull();
    expect(restartBtn?.textContent).toContain("Restart to apply v0.3.0");
    expect(restartBtn?.disabled).toBe(false);
    act(() => {
      restartBtn?.click();
    });
    expect(restartToApplyUpdate).toHaveBeenCalledTimes(1);
  });
});

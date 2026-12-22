// @vitest-environment happy-dom

import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { setLocale } from "@/lib/i18n";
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
});

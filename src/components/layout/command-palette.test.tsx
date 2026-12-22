// @vitest-environment happy-dom

import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import * as api from "@/lib/api";
import { setLocale } from "@/lib/i18n";
import { useApp } from "@/lib/store";
import type { Session } from "@/lib/types";
import { CommandPalette } from "./command-palette";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

function setInputValue(input: HTMLInputElement, value: string) {
  const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set;
  setter?.call(input, value);
  input.dispatchEvent(new Event("input", { bubbles: true }));
}

describe("CommandPalette DOM", () => {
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

  it("renders nothing in body when closed", () => {
    useApp.setState({ commandPaletteOpen: false });
    act(() => {
      root.render(<CommandPalette />);
    });
    expect(document.body.querySelector("input")).toBeNull();
  });

  it("filters sessions by query and invokes selectSession on Enter", () => {
    const selectSession = vi.fn().mockResolvedValue(undefined);
    const closeCommandPalette = vi.fn();
    vi.spyOn(api, "searchMessages").mockResolvedValue([]);

    const mockSessions: Session[] = [
      {
        id: "s-budget",
        title: "Q4 Budget Audit",
        connectionId: "conn-1",
        modelId: "gpt-4.1",
        thinkingLevel: "medium",
        executionMode: "smart",
        pinned: false,
        preview: "",
        mcpIds: [],
        messageCount: 2,
        projectId: null,
        goal: null,
        createdAt: "2026-12-15T00:00:00Z",
        updatedAt: "2026-12-15T00:00:00Z",
      },
      {
        id: "s-other",
        title: "Refactor Parser",
        connectionId: "conn-1",
        modelId: "gpt-4.1",
        thinkingLevel: "medium",
        executionMode: "smart",
        pinned: false,
        preview: "",
        mcpIds: [],
        messageCount: 1,
        projectId: null,
        goal: null,
        createdAt: "2026-12-15T00:00:00Z",
        updatedAt: "2026-12-15T00:00:00Z",
      },
    ];

    useApp.setState({
      commandPaletteOpen: true,
      sessions: mockSessions,
      projects: [],
      skills: [],
      activeSessionId: null,
      selectSession,
      closeCommandPalette,
    });

    act(() => {
      root.render(<CommandPalette />);
    });

    const input = document.body.querySelector<HTMLInputElement>("input");
    expect(input).not.toBeNull();
    expect(document.body.textContent).toContain("Q4 Budget Audit");
    expect(document.body.textContent).toContain("Refactor Parser");

    act(() => {
      if (input) setInputValue(input, "Budget");
    });

    expect(document.body.textContent).toContain("Q4 Budget Audit");
    expect(document.body.textContent).not.toContain("Refactor Parser");

    act(() => {
      input?.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    });

    expect(closeCommandPalette).toHaveBeenCalledTimes(1);
    expect(selectSession).toHaveBeenCalledWith("s-budget");
  });

  it("jumps directly to the matched messageId when selecting a search hit", async () => {
    vi.useFakeTimers();
    const jumpToMessage = vi.fn().mockResolvedValue(undefined);
    const closeCommandPalette = vi.fn();
    vi.spyOn(api, "searchMessages").mockResolvedValue([
      {
        messageId: "msg-42",
        sessionId: "s-budget",
        sessionTitle: "Q4 Budget Audit",
        role: "assistant",
        snippet: "Total [[Q4]] variance is 4%",
        createdAt: "2026-12-15T00:00:00Z",
      },
    ]);

    useApp.setState({
      commandPaletteOpen: true,
      sessions: [],
      projects: [],
      skills: [],
      activeSessionId: null,
      jumpToMessage,
      closeCommandPalette,
    });

    act(() => {
      root.render(<CommandPalette />);
    });

    const input = document.body.querySelector<HTMLInputElement>("input");
    act(() => {
      if (input) setInputValue(input, "variance");
    });

    await act(async () => {
      await vi.advanceTimersByTimeAsync(200);
    });

    expect(document.body.textContent).toContain("Q4 Budget Audit");
    expect(document.body.textContent).toContain("variance is 4%");

    act(() => {
      input?.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    });

    expect(closeCommandPalette).toHaveBeenCalledTimes(1);
    expect(jumpToMessage).toHaveBeenCalledWith("s-budget", "msg-42");
    vi.useRealTimers();
  });
});

// @vitest-environment happy-dom

import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { setLocale } from "@/lib/i18n";
import type { ContextStats } from "@/lib/types";
import { ContextUsage } from "./context-usage";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const sampleStats: ContextStats = {
  sessionId: "s1",
  usedTokens: 50_000,
  contextWindow: 128_000,
  percent: 39,
  compactionReserveTokens: 16_000,
  estimated: false,
  segments: [{ key: "messages", tokens: 50_000, percent: 39 }],
  topItems: [],
  usage: {
    inputTokens: 40_000,
    outputTokens: 10_000,
    cacheReadTokens: 0,
    cacheWriteTokens: 0,
    totalTokens: 50_000,
    compactionReserveTokens: 16_000,
    systemPromptTokens: 2_000,
    skillsTokens: 0,
    toolsTokens: 1_000,
    turns: 3,
    toolCalls: 2,
    updatedAt: "2026-12-22T00:00:00Z",
  },
};

describe("ContextUsage /compact button state", () => {
  let container: HTMLDivElement;
  let root: Root;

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
    vi.restoreAllMocks();
  });

  function openReportAndFindCompactButton(): HTMLButtonElement {
    const pill = container.querySelector("button[aria-expanded]") as HTMLButtonElement;
    act(() => {
      pill.click();
    });
    const openReportBtn = Array.from(container.querySelectorAll("button")).find((btn) =>
      btn.textContent?.includes("Open full context report"),
    );
    expect(openReportBtn).toBeDefined();
    act(() => {
      openReportBtn?.click();
    });
    const compactBtn = Array.from(document.body.querySelectorAll("button")).find((btn) =>
      btn.textContent?.includes("Run /compact"),
    );
    expect(compactBtn).toBeDefined();
    return compactBtn as HTMLButtonElement;
  }

  it("enables Run /compact when idle with an active session and triggers onCompact", async () => {
    const onCompact = vi.fn().mockResolvedValue(undefined);
    act(() => {
      root.render(
        <ContextUsage
          stats={sampleStats}
          loading={false}
          streaming={false}
          hasSession={true}
          onCompact={onCompact}
        />,
      );
    });

    const compactBtn = openReportAndFindCompactButton();
    expect(compactBtn.disabled).toBe(false);
    await act(async () => {
      compactBtn.click();
    });
    expect(onCompact).toHaveBeenCalledTimes(1);
  });

  it("disables Run /compact while streaming or before a session exists", () => {
    const onCompact = vi.fn().mockResolvedValue(undefined);
    act(() => {
      root.render(
        <ContextUsage
          stats={sampleStats}
          loading={false}
          streaming={true}
          hasSession={true}
          onCompact={onCompact}
        />,
      );
    });
    expect(openReportAndFindCompactButton().disabled).toBe(true);

    act(() => {
      root.render(
        <ContextUsage
          stats={sampleStats}
          loading={false}
          streaming={false}
          hasSession={false}
          onCompact={onCompact}
        />,
      );
    });
    const compactBtn = Array.from(document.body.querySelectorAll("button")).find((btn) =>
      btn.textContent?.includes("Run /compact"),
    ) as HTMLButtonElement;
    expect(compactBtn.disabled).toBe(true);
  });
});

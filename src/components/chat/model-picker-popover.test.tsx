// @vitest-environment happy-dom

import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { TooltipProvider } from "@/components/ui/tooltip";
import { setLocale } from "@/lib/i18n";
import { useApp } from "@/lib/store";
import { Composer } from "./composer";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

describe("Composer model picker popover", () => {
  let container: HTMLDivElement;
  let root: Root;

  beforeEach(() => {
    setLocale("en");
    container = document.createElement("div");
    document.body.appendChild(container);
    root = createRoot(container);

    const manyModels = Array.from({ length: 40 }, (_, i) => `model-option-${i + 1}`);
    useApp.setState({
      activeSessionId: "s1",
      sessions: [
        {
          id: "s1",
          title: "Chat",
          connectionId: "conn-1",
          modelId: "model-option-1",
          thinkingLevel: "medium",
          executionMode: "smart",
          pinned: false,
          preview: "",
          mcpIds: [],
          projectId: null,
          messageCount: 0,
          createdAt: "2026-12-22T00:00:00Z",
          updatedAt: "2026-12-22T00:00:00Z",
        },
      ],
      modelConnections: [
        {
          id: "conn-1",
          name: "Corp Gateway",
          provider: "openai",
          protocol: "openai-completions",
          baseUrl: "http://127.0.0.1:4000",
          apiKey: "",
          apiKeySet: true,
          models: manyModels,
          defaultModelId: "model-option-1",
          modelMetadata: {},
          createdAt: "2026-12-22T00:00:00Z",
          updatedAt: "2026-12-22T00:00:00Z",
        },
      ],
      activeConnectionId: "conn-1",
      activeModelId: "model-option-1",
      setModel: vi.fn().mockResolvedValue(undefined),
    });
  });

  afterEach(() => {
    act(() => {
      root.unmount();
    });
    container.remove();
  });

  it("renders a fixed-height scrollable window with pinned search and footer", () => {
    act(() => {
      root.render(
        <TooltipProvider>
          <Composer />
        </TooltipProvider>,
      );
    });

    const trigger = container.querySelector(
      'button[aria-label*="Corp Gateway"]',
    ) as HTMLButtonElement | null;
    expect(trigger).not.toBeNull();

    act(() => {
      trigger!.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, button: 0 }));
      trigger!.click();
    });

    const content = document.body.querySelector(
      '[data-testid="model-picker-content"]',
    ) as HTMLElement | null;
    expect(content).not.toBeNull();
    expect(content!.className).toContain("h-[min(25rem,var(--radix-dropdown-menu-content-available-height))]");
    expect(content!.className).toContain("overflow-hidden");
    expect(content!.className).toContain("flex-col");

    const list = content!.querySelector('[data-testid="model-picker-list"]') as HTMLElement | null;
    expect(list).not.toBeNull();
    expect(list!.className).toContain("flex-1");
    expect(list!.className).toContain("overflow-y-auto");

    const searchInput = content!.querySelector("input") as HTMLInputElement | null;
    expect(searchInput).not.toBeNull();
    expect(list!.contains(searchInput!)).toBe(false);
    expect(content!.textContent).toContain("Manage connections");

    // Typing filters the scrollable list while keeping fixed window height & footer intact.
    act(() => {
      const setter = Object.getOwnPropertyDescriptor(
        HTMLInputElement.prototype,
        "value",
      )?.set;
      setter?.call(searchInput!, "option-37");
      searchInput!.dispatchEvent(new Event("input", { bubbles: true }));
    });
    expect(list!.textContent).toContain("model-option-37");
    expect(list!.textContent).not.toContain("model-option-12");
    expect(content!.className).toContain("h-[min(25rem,var(--radix-dropdown-menu-content-available-height))]");
  });
});

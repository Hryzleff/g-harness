// @vitest-environment happy-dom

import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { TooltipProvider } from "@/components/ui/tooltip";
import { setLocale } from "@/lib/i18n";
import { useApp } from "@/lib/store";
import { isMacPlatform, TitleBar } from "./titlebar";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

vi.mock("@/lib/api", () => ({
  isTauri: true,
}));

vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    isMaximized: vi.fn().mockResolvedValue(false),
    onResized: vi.fn().mockResolvedValue(() => {}),
    minimize: vi.fn().mockResolvedValue(undefined),
    toggleMaximize: vi.fn().mockResolvedValue(undefined),
    close: vi.fn().mockResolvedValue(undefined),
  }),
}));

describe("TitleBar platform chrome", () => {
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

  it("detects Apple platforms accurately", () => {
    expect(isMacPlatform("MacIntel")).toBe(true);
    expect(isMacPlatform("Win32")).toBe(false);
    expect(isMacPlatform("Linux x86_64")).toBe(false);
  });

  it("reserves traffic-light inset and omits Windows controls on macOS", () => {
    act(() => {
      root.render(
        <TooltipProvider>
          <TitleBar platformOverride="MacIntel" />
        </TooltipProvider>,
      );
    });

    const brand = container.querySelector('[data-testid="titlebar-brand"]');
    expect(brand?.className).toContain("pl-[5rem]");
    expect(container.textContent).toContain("⌘ K");
    expect(container.querySelector('[aria-label="Minimize window"]')).toBeNull();
    expect(container.querySelector('[aria-label="Close window"]')).toBeNull();
  });

  it("renders Windows controls on the right and standard brand padding on Windows", () => {
    act(() => {
      root.render(
        <TooltipProvider>
          <TitleBar platformOverride="Win32" />
        </TooltipProvider>,
      );
    });

    const brand = container.querySelector('[data-testid="titlebar-brand"]');
    expect(brand?.className).not.toContain("pl-[5rem]");
    expect(container.textContent).toContain("Ctrl K");
    expect(container.querySelector('[aria-label="Minimize window"]')).not.toBeNull();
    expect(container.querySelector('[aria-label="Maximize window"]')).not.toBeNull();
    expect(container.querySelector('[aria-label="Close window"]')).not.toBeNull();
  });
});

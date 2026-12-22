// @vitest-environment happy-dom

import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { setLocale } from "@/lib/i18n";
import { useApp } from "@/lib/store";
import { EmptyState } from "./empty-state";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

describe("EmptyState DOM", () => {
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

  it("opens the audit settings section directly and wires updated slash shortcuts", () => {
    const openSettingsSection = vi.fn();
    const setDraft = vi.fn();

    useApp.setState({
      modelConnections: [
        {
          id: "c1",
          name: "Local",
          provider: "custom",
          protocol: "openai-completions",
          baseUrl: "http://127.0.0.1:8000/v1",
          apiKey: "",
          apiKeySet: true,
          models: ["m1"],
          defaultModelId: "m1",
          modelMetadata: {},
          createdAt: "2026-12-15T00:00:00Z",
          updatedAt: "2026-12-15T00:00:00Z",
        },
      ],
      templates: [],
      servers: [],
      openSettingsSection,
      setDraft,
    });

    act(() => {
      root.render(<EmptyState />);
    });

    const auditBtn = Array.from(container.querySelectorAll("button")).find((btn) =>
      btn.textContent?.includes("audit"),
    );
    expect(auditBtn).toBeDefined();
    act(() => {
      auditBtn?.click();
    });
    expect(openSettingsSection).toHaveBeenCalledWith("audit");

    const planBtn = Array.from(container.querySelectorAll("button")).find(
      (btn) => btn.textContent?.trim() === "/plan",
    );
    expect(planBtn).toBeDefined();
    act(() => {
      planBtn?.click();
    });
    expect(setDraft).toHaveBeenCalledWith("/plan ");
  });
});

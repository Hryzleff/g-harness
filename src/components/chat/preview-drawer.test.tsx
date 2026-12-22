// @vitest-environment happy-dom

import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { setLocale } from "@/lib/i18n";
import { useApp } from "@/lib/store";
import { normalizePreviewAddress, PreviewDrawer } from "./preview-drawer";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const mocks = vi.hoisted(() => ({
  openPreview: vi.fn(),
  openExternalUrl: vi.fn(),
}));

vi.mock("@/lib/api", () => ({
  isTauri: false,
  openPreview: mocks.openPreview,
  openExternalUrl: mocks.openExternalUrl,
}));

describe("PreviewDrawer", () => {
  let container: HTMLDivElement;
  let root: Root;
  const initialState = useApp.getState();

  beforeEach(() => {
    mocks.openPreview.mockReset();
    mocks.openExternalUrl.mockReset();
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

  it("normalizes loopback addresses while leaving explicit URLs and local paths intact", () => {
    expect(normalizePreviewAddress("localhost:5173")).toBe("http://localhost:5173");
    expect(normalizePreviewAddress("127.0.0.1:8080/app")).toBe("http://127.0.0.1:8080/app");
    expect(normalizePreviewAddress("https://example.com")).toBe("https://example.com");
    expect(normalizePreviewAddress("dist/report.html")).toBe("dist/report.html");
  });

  it("renders inline HTML previews, toggles viewports, navigates history, and closes", () => {
    act(() => {
      useApp.getState().openInlineHtmlPreview("<h1>First</h1>", "First");
      useApp.getState().openInlineHtmlPreview("<h1>Second</h1>", "Second");
      root.render(<PreviewDrawer />);
    });

    const iframe = container.querySelector('[data-testid="preview-iframe"]') as HTMLIFrameElement;
    expect(iframe).not.toBeNull();
    expect(iframe.getAttribute("srcdoc")).toContain("<h1>Second</h1>");

    const mobileBtn = container.querySelector('[data-testid="preview-viewport-mobile"]') as HTMLButtonElement;
    act(() => {
      mobileBtn.click();
    });
    const frame = container.querySelector('[data-testid="preview-viewport-frame"]');
    expect(frame?.className).toContain("w-[390px]");

    const backBtn = container.querySelector('[data-testid="preview-back"]') as HTMLButtonElement;
    expect(backBtn.disabled).toBe(false);
    act(() => {
      backBtn.click();
    });
    const prevIframe = container.querySelector('[data-testid="preview-iframe"]') as HTMLIFrameElement;
    expect(prevIframe.getAttribute("srcdoc")).toContain("<h1>First</h1>");

    const closeBtn = container.querySelector('[data-testid="preview-close"]') as HTMLButtonElement;
    act(() => {
      closeBtn.click();
    });
    expect(container.querySelector('[data-testid="preview-drawer"]')).toBeNull();
  });

  it("submits normalized localhost URL from the address bar", async () => {
    mocks.openPreview.mockResolvedValueOnce({
      sessionId: "s1",
      kind: "html",
      html: "<h1>Dev Server</h1>",
      title: "localhost:3000",
      filePath: null,
    });
    act(() => {
      useApp.setState({ activeSessionId: "s1" });
      useApp.getState().openPreviewDrawer();
      root.render(<PreviewDrawer />);
    });

    const input = container.querySelector('[data-testid="preview-address"]') as HTMLInputElement;
    const form = input.closest("form") as HTMLFormElement;
    expect(input).not.toBeNull();

    await act(async () => {
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set;
      setter?.call(input, "localhost:3000");
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await act(async () => {
      form.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    });

    expect(mocks.openPreview).toHaveBeenCalledWith("s1", "http://localhost:3000", undefined);
    expect(useApp.getState().previewItem?.title).toBe("localhost:3000");
  });
});

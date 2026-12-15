// @vitest-environment happy-dom

import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { setLocale } from "@/lib/i18n";
import { DiffViewer, parseDiffLines, type CheckpointView, type DiffLineComment } from "./diff-viewer";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const SAMPLE_CHECKPOINT: CheckpointView = {
  id: "cp-1",
  sessionId: "sess-1",
  messageId: "msg-1",
  createdAt: "2026-12-15T00:00:00Z",
  files: [
    {
      path: "src/app.ts",
      existedBefore: true,
      beforeContent: "const a = 1;\n",
      afterContent: "const a = 2;\n",
      diff: "--- a/src/app.ts\n+++ b/src/app.ts\n@@ -1 +1 @@\n-const a = 1;\n+const a = 2;\n",
    },
    {
      path: "notes.md",
      existedBefore: false,
      beforeContent: null,
      afterContent: "# Hello\n",
      diff: "--- /dev/null\n+++ b/notes.md\n@@ -0,0 +1 @@\n+# Hello\n",
    },
  ],
};

describe("DiffViewer DOM", () => {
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
  });

  it("renders nothing when checkpoint has no changed files", () => {
    act(() => {
      root.render(
        <DiffViewer
          checkpoint={{ ...SAMPLE_CHECKPOINT, files: [] }}
          onRollback={vi.fn()}
        />,
      );
    });
    expect(container.innerHTML).toBe("");
  });

  it("expands file list and renders unified diff lines with +/- classes", () => {
    act(() => {
      root.render(<DiffViewer checkpoint={SAMPLE_CHECKPOINT} />);
    });

    const trigger = container.querySelector<HTMLButtonElement>("button[aria-expanded]");
    expect(trigger).not.toBeNull();
    expect(trigger?.getAttribute("aria-expanded")).toBe("false");
    expect(trigger?.textContent).toContain("2 files changed");

    act(() => {
      trigger?.click();
    });

    expect(trigger?.getAttribute("aria-expanded")).toBe("true");
    expect(container.textContent).toContain("app.ts");
    expect(container.textContent).toContain("notes.md");
    expect(container.textContent).toContain("Modified");
    expect(container.textContent).toContain("Created");

    const removedLine = Array.from(container.querySelectorAll("div")).find(
      (el) => el.textContent === "-const a = 1;",
    );
    const addedLine = Array.from(container.querySelectorAll("div")).find(
      (el) => el.textContent === "+const a = 2;",
    );
    expect(removedLine?.className).toContain("text-destructive");
    expect(addedLine?.className).toContain("text-success");
  });

  it("triggers onRollback after two-step inline confirmation", () => {
    const onRollback = vi.fn();
    act(() => {
      root.render(<DiffViewer checkpoint={SAMPLE_CHECKPOINT} onRollback={onRollback} />);
    });

    const armBtn = container.querySelector<HTMLButtonElement>('button[aria-label="Rollback"]');
    expect(armBtn).not.toBeNull();
    act(() => {
      armBtn?.click();
    });

    expect(onRollback).not.toHaveBeenCalled();
    const confirmBtn = Array.from(container.querySelectorAll("button")).find(
      (btn) => btn.textContent === "Yes",
    );
    expect(confirmBtn).toBeDefined();
    act(() => {
      confirmBtn?.click();
    });

    expect(onRollback).toHaveBeenCalledTimes(1);
    expect(onRollback).toHaveBeenCalledWith("cp-1");
  });

  it("tracks line numbers across hunks via parseDiffLines", () => {
    const parsed = parseDiffLines(
      "--- a/foo.ts\n+++ b/foo.ts\n@@ -10,3 +10,3 @@\n ctx\n-old\n+new\n",
    );
    expect(parsed.map((line) => [line.kind, line.oldLine, line.newLine])).toEqual([
      ["meta", null, null],
      ["meta", null, null],
      ["hunk", null, null],
      ["ctx", 10, 10],
      ["del", 11, null],
      ["add", null, 11],
    ]);
  });

  it("submits inline diff line comment and cancels cleanly on Escape", () => {
    const onCommentLine = vi.fn<(entry: DiffLineComment) => void>();
    act(() => {
      root.render(
        <DiffViewer checkpoint={SAMPLE_CHECKPOINT} onCommentLine={onCommentLine} />,
      );
    });

    const trigger = container.querySelector<HTMLButtonElement>("button[aria-expanded]");
    act(() => {
      trigger?.click();
    });

    const commentButtons = Array.from(
      container.querySelectorAll<HTMLButtonElement>('button[aria-label="Comment on line"]'),
    );
    expect(commentButtons.length).toBeGreaterThan(0);

    // Open and cancel with Escape first
    act(() => {
      commentButtons[0].click();
    });
    const inputAfterOpen = container.querySelector<HTMLInputElement>("input[type='text']");
    expect(inputAfterOpen).not.toBeNull();
    act(() => {
      inputAfterOpen?.dispatchEvent(
        new KeyboardEvent("keydown", { key: "Escape", bubbles: true }),
      );
    });
    expect(container.querySelector("input[type='text']")).toBeNull();
    expect(onCommentLine).not.toHaveBeenCalled();

    // Open on the added line (+const a = 2;) and submit via Quote button
    act(() => {
      commentButtons[1].click();
    });
    const input = container.querySelector<HTMLInputElement>("input[type='text']");
    expect(input).not.toBeNull();
    act(() => {
      const setter = Object.getOwnPropertyDescriptor(
        HTMLInputElement.prototype,
        "value",
      )?.set;
      setter?.call(input, "rename to b");
      input?.dispatchEvent(new Event("input", { bubbles: true }));
    });
    const quoteBtn = Array.from(container.querySelectorAll("button")).find(
      (btn) => btn.textContent === "Quote",
    );
    expect(quoteBtn).toBeDefined();
    act(() => {
      quoteBtn?.click();
    });

    expect(onCommentLine).toHaveBeenCalledTimes(1);
    expect(onCommentLine).toHaveBeenCalledWith({
      filePath: "src/app.ts",
      lineNumber: 1,
      lineText: "+const a = 2;",
      comment: "rename to b",
    });
  });
});

import { describe, expect, it } from "vitest";
import {
  composeWithQuotes,
  computePopoverPosition,
  formatQuotedText,
  previewQuoteLine,
} from "./selection-quote";

describe("formatQuotedText", () => {
  it("prefixes every line with Markdown quote markers", () => {
    expect(formatQuotedText("  update_steps.\n\nnext line  ")).toBe(
      "> update_steps.\n>\n> next line",
    );
    expect(formatQuotedText("   \n  ")).toBe("");
  });
});

describe("previewQuoteLine", () => {
  it("collapses newlines and extra whitespace into one clean line", () => {
    expect(previewQuoteLine("  tauri/cust\n\n  h.test.ts  ")).toBe("tauri/cust h.test.ts");
  });
});

describe("composeWithQuotes", () => {
  it("combines one or more structured quotes with the message body", () => {
    expect(composeWithQuotes(["update_steps"], "How does this work?")).toBe(
      "> update_steps\n\nHow does this work?",
    );
    expect(composeWithQuotes(["first", "second"], "Compare")).toBe(
      "> first\n\n> second\n\nCompare",
    );
    expect(composeWithQuotes([], "Plain message")).toBe("Plain message");
  });
});

describe("computePopoverPosition", () => {
  const viewport = { width: 1200, height: 800 };
  const popover = { width: 260, height: 34 };

  it("centers below the selection when space permits", () => {
    const pos = computePopoverPosition(
      { top: 200, bottom: 220, left: 400, right: 500, width: 100, height: 20 },
      viewport,
      popover,
    );
    expect(pos).toEqual({ top: 228, left: 320 });
  });

  it("flips above the selection near the bottom edge and clamps horizontally", () => {
    const pos = computePopoverPosition(
      { top: 750, bottom: 775, left: 10, right: 60, width: 50, height: 25 },
      viewport,
      popover,
    );
    expect(pos).toEqual({ top: 708, left: 12 });
  });
});

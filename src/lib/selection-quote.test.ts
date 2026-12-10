import { describe, expect, it } from "vitest";
import {
  appendQuoteToDraft,
  buildSideQuestionDraft,
  computePopoverPosition,
  formatQuotedText,
} from "./selection-quote";

describe("formatQuotedText", () => {
  it("prefixes every line with Markdown quote markers", () => {
    expect(formatQuotedText("  update_steps.\n\nnext line  ")).toBe(
      "> update_steps.\n>\n> next line",
    );
    expect(formatQuotedText("   \n  ")).toBe("");
  });
});

describe("appendQuoteToDraft", () => {
  it("starts a clean quoted draft or appends after existing text", () => {
    expect(appendQuoteToDraft("", "hello")).toBe("> hello\n\n");
    expect(appendQuoteToDraft("Check this:", "line 1\nline 2")).toBe(
      "Check this:\n\n> line 1\n> line 2\n\n",
    );
  });
});

describe("buildSideQuestionDraft", () => {
  it("wraps selection in a /btw command without duplicating /btw", () => {
    expect(buildSideQuestionDraft("", "update_steps")).toBe("/btw\n> update_steps\n\n");
    expect(buildSideQuestionDraft("why?", "update_steps")).toBe("/btw\n> update_steps\n\nwhy?");
    expect(buildSideQuestionDraft("/btw first", "second")).toBe("/btw first\n\n> second\n\n");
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

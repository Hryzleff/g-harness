import { describe, expect, it } from "vitest";
import {
  filterNamedItems,
  parseSnippet,
  sanitizeExportFilename,
} from "./command-palette";

describe("parseSnippet", () => {
  it("parses highlighted segments without HTML injection", () => {
    expect(parseSnippet("Check [[revenue]] and [[логистика]] today")).toEqual([
      { text: "Check ", highlight: false },
      { text: "revenue", highlight: true },
      { text: " and ", highlight: false },
      { text: "логистика", highlight: true },
      { text: " today", highlight: false },
    ]);
  });

  it("keeps unclosed markers literal", () => {
    expect(parseSnippet("Broken [[marker without end")).toEqual([
      { text: "Broken [[marker without end", highlight: false },
    ]);
    expect(parseSnippet("")).toEqual([]);
  });
});

describe("filterNamedItems", () => {
  it("filters case-insensitively including Cyrillic and respects limit", () => {
    const items = [
      { id: "1", name: "Финансы Q4" },
      { id: "2", name: "Логистика и склад" },
      { id: "3", name: "Финансовый аудит" },
    ];
    expect(filterNamedItems(items, "финанс", (item) => item.name, 10)).toEqual([
      { id: "1", name: "Финансы Q4" },
      { id: "3", name: "Финансовый аудит" },
    ]);
    expect(filterNamedItems(items, "", (item) => item.name, 2)).toHaveLength(2);
  });
});

describe("sanitizeExportFilename", () => {
  it("strips unsafe OS filename characters and preserves Cyrillic", () => {
    expect(sanitizeExportFilename('Договор: "Альфа"/2026?')).toBe("Договор-Альфа-2026.md");
    expect(sanitizeExportFilename("   ???   ")).toBe("chat.md");
    expect(sanitizeExportFilename("notes.md")).toBe("notes.md");
  });
});

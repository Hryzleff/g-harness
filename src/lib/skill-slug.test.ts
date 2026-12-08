import { describe, expect, it } from "vitest";
import { duplicateSlug, isValidSlug } from "./skill-slug";

describe("duplicate skill slugs", () => {
  it("reserves room for the suffix instead of slicing it off at 64", () => {
    const base = "a".repeat(64);

    const candidate = duplicateSlug(base, []);

    expect(candidate).toBe(`${"a".repeat(59)}-copy`);
    expect(candidate).toHaveLength(64);
    expect(candidate).not.toBe(base);
    expect(isValidSlug(candidate)).toBe(true);
  });

  it("adds a counter when the copy slug is already taken", () => {
    const base = "a".repeat(64);
    const first = `${"a".repeat(59)}-copy`;

    const second = duplicateSlug(base, [first]);

    expect(second).toBe(`${"a".repeat(57)}-copy-2`);
    expect(second).toHaveLength(64);
    expect(isValidSlug(second)).toBe(true);
  });

  it("keeps counting until a free valid candidate is found", () => {
    const taken = ["review-copy", "review-copy-2", "review-copy-3"];

    expect(duplicateSlug("review", taken)).toBe("review-copy-4");
  });
});

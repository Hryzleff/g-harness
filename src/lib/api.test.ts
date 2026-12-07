import { describe, expect, it } from "vitest";
import {
  ATTACHMENT_EXTENSIONS,
  MAX_IMAGE_BYTES,
  isOversizedImage,
} from "./api";
import type { Attachment } from "./types";

function attachment(name: string, size = 0): Attachment {
  return { name, path: name, size, kind: name.split(".").pop() ?? "" };
}

describe("attachment dialog filters", () => {
  it("image_extensions_are_selectable", () => {
    // The native dialog must offer every extension pi can turn into a native
    // `prompt.images` block; otherwise S5 images are unreachable from the UI.
    for (const extension of ["png", "jpg", "jpeg", "webp", "gif"]) {
      expect(ATTACHMENT_EXTENSIONS).toContain(extension);
    }
    // Documents keep the textual attachment path and must stay selectable.
    for (const extension of ["csv", "xlsx", "xls", "sql", "json", "txt", "md"]) {
      expect(ATTACHMENT_EXTENSIONS).toContain(extension);
    }
  });

  it("rejects only images over the backend size cap", () => {
    expect(MAX_IMAGE_BYTES).toBe(10 * 1024 * 1024);
    expect(isOversizedImage(attachment("photo.png", MAX_IMAGE_BYTES))).toBe(false);
    expect(isOversizedImage(attachment("photo.png", MAX_IMAGE_BYTES + 1))).toBe(true);
    expect(isOversizedImage(attachment("data.csv", MAX_IMAGE_BYTES + 1))).toBe(false);
    // An unknown size (the dialog does not report one) is never a rejection:
    // the backend remains authoritative instead of the UI dropping the file.
    expect(isOversizedImage(attachment("photo.png"))).toBe(false);
  });
});

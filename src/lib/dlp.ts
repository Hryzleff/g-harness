import type { VaultEntry } from "./types";

/**
 * Restores local reversible DLP placeholders (`{{PERSON_1}}`, `{{EMAIL_1}}`, ...)
 * back to their original values for local display.
 *
 * Sorted longest-token-first so `{{ORG_10}}` is never clobbered by a shorter prefix.
 */
export function unmaskWithVault(text: string, entries: readonly VaultEntry[]): string {
  if (!text || entries.length === 0 || !text.includes("{{")) {
    return text;
  }
  const sorted = [...entries].sort((a, b) => b.token.length - a.token.length);
  let out = text;
  for (const entry of sorted) {
    if (entry.token && out.includes(entry.token)) {
      out = out.split(entry.token).join(entry.original);
    }
  }
  return out;
}

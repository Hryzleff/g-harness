export type SnippetSegment = {
  text: string;
  highlight: boolean;
};

/**
 * Splits an FTS5 snippet marked with `[[...]]` into safe plain-text segments
 * without HTML injection. Unclosed markers are kept literal.
 */
export function parseSnippet(snippet: string): SnippetSegment[] {
  if (!snippet) return [];
  const segments: SnippetSegment[] = [];
  let cursor = 0;
  while (cursor < snippet.length) {
    const start = snippet.indexOf("[[", cursor);
    if (start === -1) {
      segments.push({ text: snippet.slice(cursor), highlight: false });
      break;
    }
    const end = snippet.indexOf("]]", start + 2);
    if (end === -1) {
      segments.push({ text: snippet.slice(cursor), highlight: false });
      break;
    }
    if (start > cursor) {
      segments.push({ text: snippet.slice(cursor, start), highlight: false });
    }
    if (end > start + 2) {
      segments.push({ text: snippet.slice(start + 2, end), highlight: true });
    }
    cursor = end + 2;
  }
  return segments;
}

/**
 * Produces a filesystem-safe `.md` default filename from a chat title while
 * preserving Cyrillic and Latin letters/digits.
 */
export function sanitizeExportFilename(title: string): string {
  const cleaned = title
    .trim()
    .replace(/[<>:"/\\|?*\x00-\x1f]+/g, "-")
    .replace(/\s+/g, "-")
    .replace(/-+/g, "-")
    .replace(/^[.-]+|[.-]+$/g, "");
  const base = cleaned.slice(0, 80).replace(/-+$/g, "") || "chat";
  return base.toLowerCase().endsWith(".md") ? base : `${base}.md`;
}

export type PaletteActionItem = {
  id: "new-chat" | "open-settings" | "open-audit" | "export-chat";
  label: string;
  keywords?: string;
};

export function filterNamedItems<T>(
  items: readonly T[],
  query: string,
  textOf: (item: T) => string,
  limit = 6,
): T[] {
  const normalized = query.trim().toLowerCase();
  const matched = normalized
    ? items.filter((item) => textOf(item).toLowerCase().includes(normalized))
    : [...items];
  return matched.slice(0, limit);
}

import type { Link, Root, Text } from "mdast";
import { SKIP, visit } from "unist-util-visit";

/**
 * URL scheme used by `remarkFilePaths`. It is not a real, navigable scheme:
 * `markdown.tsx` routes it to the `open_project_path` command and never lets the
 * browser follow it.
 */
export const FILE_LINK_PREFIX = "gh-file:";

/**
 * Node types whose text must never be rewritten: code spans and fences, links
 * the author already wrote, and image/definition children.
 */
const SKIPPED_NODE_TYPES = new Set([
  "code",
  "inlineCode",
  "link",
  "linkReference",
  "image",
  "imageReference",
  "definition",
]);

/**
 * Extensions that make a slash-containing token look like a project file. A bare
 * word (`README.md`) or a slash path with an unknown extension (`src/main`) stays
 * plain text: wrapping every dotted phrase would turn ordinary prose into links.
 */
const FILE_EXTENSIONS = [
  "tsx?",
  "jsx?",
  "mjs",
  "cjs",
  "rs",
  "py",
  "go",
  "rb",
  "php",
  "java",
  "kt",
  "kts",
  "swift",
  "scala",
  "cs",
  "c",
  "h",
  "cc",
  "cpp",
  "cxx",
  "hpp",
  "hh",
  "m",
  "mm",
  "sql",
  "json",
  "jsonc",
  "toml",
  "ya?ml",
  "mdx?",
  "css",
  "scss",
  "sass",
  "less",
  "html?",
  "xml",
  "sh",
  "bash",
  "zsh",
  "fish",
  "ps1",
  "bat",
  "cmd",
  "ini",
  "cfg",
  "conf",
  "env",
  "lock",
  "proto",
  "graphql",
  "gql",
  "vue",
  "svelte",
  "astro",
  "txt",
  "csv",
  "tsv",
];

/**
 * `path/to/file.ext` with an optional `:line`.
 *
 * - At least one slash is required (`(?:segment/)+`).
 * - The lookbehind keeps a URL such as `https://example.com/a/b.ts` intact: the
 *   only match there would start after `/` and is therefore rejected.
 * - The lookahead stops the match at the extension instead of eating the rest of
 *   a longer word (`foo.tsx` must not match as `foo.ts`).
 * - `./` and `../` prefixes are consumed so the visible text stays one piece.
 */
const FILE_PATH_PATTERN = new RegExp(
  String.raw`(?<![\w./\\~-])((?:\.{1,2}/)*(?:[\w@+-]+/)+[\w@+-]+(?:\.[\w@+-]+)*\.(?:${FILE_EXTENSIONS.join("|")}))(?::(\d+))?(?![\w/-])`,
  "g",
);

/** Splits one text node into text and `gh-file:` links. */
function splitText(node: Text): Array<Text | Link> {
  const parts: Array<Text | Link> = [];
  let last = 0;
  for (const match of node.value.matchAll(FILE_PATH_PATTERN)) {
    const index = match.index ?? 0;
    if (index > last) {
      parts.push({ type: "text", value: node.value.slice(last, index) });
    }
    const path = match[1];
    const line = match[2];
    parts.push({
      type: "link",
      url: line ? `${FILE_LINK_PREFIX}${path}:${line}` : `${FILE_LINK_PREFIX}${path}`,
      title: null,
      children: [{ type: "text", value: match[0] }],
    });
    last = index + match[0].length;
  }
  if (last === 0) return [node];
  if (last < node.value.length) {
    parts.push({ type: "text", value: node.value.slice(last) });
  }
  return parts;
}

/**
 * Wraps `path/to/file.ext[:line]` in text nodes into links whose URL is
 * `gh-file:<path>[:<line>]`.
 *
 * Code spans, fenced blocks, images and links the author already wrote are left
 * untouched, so a path in `inline code` keeps rendering as code.
 */
export function remarkFilePaths(): (tree: Root) => void {
  return (tree) => {
    visit(tree, (node, index, parent) => {
      if (SKIPPED_NODE_TYPES.has(node.type)) return SKIP;
      if (node.type !== "text" || index === undefined || !parent) return;
      const parts = splitText(node);
      if (parts.length === 1 && parts[0] === node) return;
      parent.children.splice(index, 1, ...parts);
      // Resume after the nodes just inserted; their text is already final.
      return index + parts.length;
    });
  };
}

/** Parses a `gh-file:` URL back into the path to open and its line, if any. */
export function fileLinkTarget(
  url: string | null | undefined,
): { path: string; line: number | null } | null {
  if (!url?.startsWith(FILE_LINK_PREFIX)) return null;
  const payload = url.slice(FILE_LINK_PREFIX.length);
  const match = /^(.*?)(?::(\d+))?$/.exec(payload);
  const path = match?.[1] ?? "";
  if (!path) return null;
  const line = match?.[2];
  return { path, line: line ? Number(line) : null };
}

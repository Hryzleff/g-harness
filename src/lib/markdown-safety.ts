import { defaultSchema } from "rehype-sanitize";
import type { Options as SanitizeSchema } from "rehype-sanitize";

/**
 * Content-Security-Policy injected into the ` ```html ` preview iframe.
 *
 * `default-src 'none'` blocks every request class; inline styles and scripts are
 * allowed because interactive previews are the point of the block. `connect-src
 * 'none'` keeps the preview from talking to the network even though the page runs
 * on an opaque origin.
 */
export const HTML_PREVIEW_CSP =
  "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src data: blob:; font-src data:; connect-src 'none'";

/**
 * Sandbox flags for the ` ```html ` preview. `allow-scripts` without
 * `allow-same-origin` gives the preview an opaque origin: it cannot touch the
 * parent window, Tauri IPC, or the app's storage.
 */
export const HTML_PREVIEW_SANDBOX = "allow-scripts";

/** Prefixes the untouched HTML with the CSP meta tag. */
export function htmlSrcDoc(code: string): string {
  return `<meta http-equiv="Content-Security-Policy" content="${HTML_PREVIEW_CSP}">\n${code}`;
}

const SAFE_LINK_PROTOCOLS = new Set(["http", "https", "mailto"]);

/**
 * Returns the href when it is a plain `http`/`https`/`mailto` URL, otherwise
 * `undefined` so the anchor is rendered without a destination.
 *
 * The scheme probe strips ASCII whitespace and control characters first: browsers
 * ignore `java\nscript:` and `\u0000javascript:` prefixes, so the check must see
 * what the browser would see, not the raw string.
 */
export function sanitizeLink(href: string | undefined): string | undefined {
  if (!href) return undefined;
  const probe = href.replace(/[\u0000-\u0020\u007f]+/g, "");
  const scheme = /^([a-z][a-z0-9+.-]*):/i.exec(probe)?.[1]?.toLowerCase();
  if (!scheme || !SAFE_LINK_PROTOCOLS.has(scheme)) return undefined;
  return href.trim();
}

const FENCE_OPEN = /^ {0,3}(`{3,}|~{3,})(.*)$/;

/**
 * Tracks fenced code blocks and reports whether the last fence is closed.
 *
 * While streaming, an open fence means `rehype-highlight` is skipped for the whole
 * message: highlighting a half-received block burns CPU on every chunk and the
 * tree would be re-highlighted from scratch anyway.
 */
export function isFenceClosed(text: string): boolean {
  let open: { marker: string; length: number } | null = null;
  for (const line of text.split(/\r?\n/)) {
    const match = FENCE_OPEN.exec(line);
    if (!match) continue;
    const marker = match[1];
    const rest = match[2];
    if (open) {
      // A closing fence uses the same character, is at least as long as the
      // opener, and carries nothing but whitespace after it.
      if (marker[0] === open.marker && marker.length >= open.length && rest.trim() === "") {
        open = null;
      }
      continue;
    }
    // Backtick fences cannot have a backtick in their info string; that line is
    // inline code in the middle of a paragraph, not a fence.
    if (marker[0] === "`" && rest.includes("`")) continue;
    open = { marker: marker[0], length: marker.length };
  }
  return open === null;
}

const BLOCKED_TAGS = [
  "base",
  "button",
  "embed",
  "form",
  "iframe",
  "link",
  "meta",
  "object",
  "script",
  "select",
  "style",
  "template",
  "textarea",
];

/**
 * Strict schema for the main Markdown DOM.
 *
 * `defaultSchema` already drops `on*` handlers; this schema also pins every
 * allowed attribute so `style`, `srcset`, and friends cannot come back, restricts
 * `href` to `http`/`https`/`mailto`, and strips the tags that could execute or
 * navigate (`script`, `iframe`, `object`, `form`, ...). `className` survives on
 * `code`/`pre`/`span` because highlight.js needs it.
 */
export const sanitizeSchema: SanitizeSchema = {
  ...defaultSchema,
  tagNames: (defaultSchema.tagNames ?? []).filter((tag) => !BLOCKED_TAGS.includes(tag)),
  strip: [...(defaultSchema.strip ?? []), ...BLOCKED_TAGS],
  attributes: {
    "*": ["id", "name"],
    a: ["href", "title"],
    blockquote: ["cite"],
    code: ["className"],
    del: ["cite", "dateTime"],
    details: ["open"],
    div: ["className"],
    img: ["src", "alt", "title", "width", "height"],
    input: ["type", "checked", "disabled"],
    ins: ["cite", "dateTime"],
    li: ["value"],
    ol: ["start", "reversed", "type"],
    pre: ["className"],
    q: ["cite"],
    span: ["className"],
    td: ["align", "colSpan", "rowSpan"],
    th: ["align", "colSpan", "rowSpan"],
  },
  protocols: {
    cite: ["http", "https"],
    href: ["http", "https", "mailto"],
    src: ["http", "https"],
  },
};

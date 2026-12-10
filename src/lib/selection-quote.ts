export type SelectionRect = {
  top: number;
  bottom: number;
  left: number;
  right: number;
  width: number;
  height: number;
};

export type ViewportSize = {
  width: number;
  height: number;
};

export type PopoverSize = {
  width: number;
  height: number;
};

/** Formats selected text as a clean Markdown blockquote. */
export function formatQuotedText(selected: string): string {
  const normalized = selected.replace(/\r\n/g, "\n").trim();
  if (!normalized) return "";
  return normalized
    .split("\n")
    .map((line) => (line.trim().length > 0 ? `> ${line}` : ">"))
    .join("\n");
}

/** Single-line collapsed preview for compact composer quote chips. */
export function previewQuoteLine(selected: string): string {
  return selected.replace(/\s+/g, " ").trim();
}

/** Combines structured composer quotes with the user's message body on send. */
export function composeWithQuotes(quotes: string[], body: string): string {
  const blocks = quotes.map(formatQuotedText).filter(Boolean);
  const trimmedBody = body.trim();
  if (blocks.length === 0) return trimmedBody;
  if (!trimmedBody) return blocks.join("\n\n");
  return `${blocks.join("\n\n")}\n\n${trimmedBody}`;
}

/**
 * Places the selection toolbar directly beneath the selection (flipping above
 * when near the bottom of the viewport) and clamps it horizontally on screen.
 */
export function computePopoverPosition(
  rect: SelectionRect,
  viewport: ViewportSize,
  popover: PopoverSize,
  margin = 12,
  gap = 8,
): { top: number; left: number } {
  const centerX = rect.left + rect.width / 2;
  const maxLeft = Math.max(margin, viewport.width - popover.width - margin);
  const left = Math.min(Math.max(margin, Math.round(centerX - popover.width / 2)), maxLeft);

  const belowTop = Math.round(rect.bottom + gap);
  const aboveTop = Math.round(rect.top - popover.height - gap);
  const fitsBelow = belowTop + popover.height + margin <= viewport.height;
  const fitsAbove = aboveTop >= margin;

  let top = belowTop;
  if (!fitsBelow && fitsAbove) {
    top = aboveTop;
  } else if (!fitsBelow) {
    top = Math.max(margin, viewport.height - popover.height - margin);
  }
  return { top, left };
}

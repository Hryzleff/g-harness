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

/** Inserts a blockquote into the composer draft and leaves room to type below. */
export function appendQuoteToDraft(draft: string, selected: string): string {
  const quote = formatQuotedText(selected);
  if (!quote) return draft;
  const trimmed = draft.trimEnd();
  if (!trimmed) return `${quote}\n\n`;
  return `${trimmed}\n\n${quote}\n\n`;
}

/** Builds a `/btw` side-question draft carrying the selected text as context. */
export function buildSideQuestionDraft(draft: string, selected: string): string {
  const quote = formatQuotedText(selected);
  if (!quote) return draft;
  const trimmed = draft.trim();
  if (!trimmed) return `/btw\n${quote}\n\n`;
  if (/^\/btw(?:\s|$)/i.test(trimmed)) {
    return `${draft.trimEnd()}\n\n${quote}\n\n`;
  }
  return `/btw\n${quote}\n\n${trimmed}`;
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

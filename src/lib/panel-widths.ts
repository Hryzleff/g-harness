/**
 * Panel widths: the drag ranges of the left sidebar and the right task drawer.
 *
 * Both panels are resizable, so their limits cannot live in a Tailwind class
 * any more. The rules are plain arithmetic and stay in one place: a drag, a
 * window resize and the stored value all go through the same clamp, which is
 * what keeps the chat column from ever collapsing to nothing.
 */

/** The chat column keeps at least this many pixels, whatever the panels want. */
export const CHAT_MIN_WIDTH = 360;

export const SIDEBAR_MIN_WIDTH = 220;
export const SIDEBAR_MAX_WIDTH = 420;
/** `18rem`, the width the sidebar had before it became resizable. */
export const SIDEBAR_DEFAULT_WIDTH = 288;

export const TASK_DRAWER_MIN_WIDTH = 360;
export const TASK_DRAWER_DEFAULT_WIDTH = 460;
/** `42rem`: what the "expand" button opens the drawer to. */
export const TASK_DRAWER_WIDE_WIDTH = 672;

/** The drawer never takes more than three quarters of the window. */
export const TASK_DRAWER_MAX_VIEWPORT_RATIO = 0.75;

export const SIDEBAR_WIDTH_KEY = "gh.sidebarWidth";
export const TASK_DRAWER_WIDTH_KEY = "gh.taskDrawerWidth";

/** The two `localStorage` methods the width helpers need. */
export type WidthStorage = {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
};

function whole(value: number): number {
  return Number.isFinite(value) ? Math.round(value) : 0;
}

/**
 * The sidebar keeps its 220 px floor even in a window too narrow for both
 * floors: a zero-width panel is worse than a tight chat column.
 */
export function clampSidebarWidth(width: number, viewportWidth: number): number {
  const ceiling = Math.max(
    SIDEBAR_MIN_WIDTH,
    Math.min(SIDEBAR_MAX_WIDTH, whole(viewportWidth) - CHAT_MIN_WIDTH),
  );
  return Math.min(Math.max(whole(width), SIDEBAR_MIN_WIDTH), ceiling);
}

/** `Math.min(75vw, window.innerWidth - sidebarWidth - 360)`, floored at 360. */
function taskDrawerCeiling(viewportWidth: number, sidebarWidth: number): number {
  const ratioLimit = whole(whole(viewportWidth) * TASK_DRAWER_MAX_VIEWPORT_RATIO);
  const spaceLeft = whole(viewportWidth) - whole(sidebarWidth) - CHAT_MIN_WIDTH;
  return Math.min(ratioLimit, spaceLeft);
}

export function clampTaskDrawerWidth(
  width: number,
  viewportWidth: number,
  sidebarWidth: number,
): number {
  const ceiling = Math.max(TASK_DRAWER_MIN_WIDTH, taskDrawerCeiling(viewportWidth, sidebarWidth));
  return Math.min(Math.max(whole(width), TASK_DRAWER_MIN_WIDTH), ceiling);
}

/** The width the "expand" button asks for: 42rem, clamped like a drag. */
export function taskDrawerWideWidth(viewportWidth: number, sidebarWidth: number): number {
  return clampTaskDrawerWidth(TASK_DRAWER_WIDE_WIDTH, viewportWidth, sidebarWidth);
}

/**
 * A stored width is a hint, not a contract: a missing, malformed or negative
 * value falls back to the default instead of producing a broken layout.
 */
export function readStoredWidth(
  storage: WidthStorage | null,
  key: string,
  fallback: number,
): number {
  if (!storage) return fallback;
  const raw = storage.getItem(key);
  if (raw === null) return fallback;
  const value = Number.parseInt(raw, 10);
  if (!Number.isFinite(value) || value <= 0) return fallback;
  return value;
}

export function storeWidth(storage: WidthStorage | null, key: string, width: number): void {
  if (!storage) return;
  storage.setItem(key, String(whole(width)));
}

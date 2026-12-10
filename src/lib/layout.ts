/**
 * Layout constants shared by the title bar and the sidebar.
 *
 * They stay literal Tailwind classes so the JIT compiler sees them in a scanned
 * source file; the two surfaces must keep the same width or the frameless
 * window shows a seam between the drag strip and the sidebar below it.
 */
export const SIDEBAR_WIDTH_CLASS = "w-[18rem]";
export const TITLEBAR_HEIGHT_CLASS = "h-9";

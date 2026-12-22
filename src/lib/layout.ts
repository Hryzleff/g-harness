/**
 * Layout constants shared by the title bar and the sidebar.
 *
 * The height stays a literal Tailwind class so the JIT compiler sees it in a
 * scanned source file. The sidebar width is no longer a class: it is dragged,
 * so the title bar reads the same clamped width from the store to keep the
 * frameless window's brand block flush with the panel below it.
 */
export const TITLEBAR_HEIGHT_CLASS = "h-10";

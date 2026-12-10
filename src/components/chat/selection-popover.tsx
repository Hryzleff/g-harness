import { type RefObject, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { useT } from "@/lib/i18n";
import { computePopoverPosition, type SelectionRect } from "@/lib/selection-quote";
import { useApp } from "@/lib/store";

type ActiveSelection = {
  text: string;
  rect: SelectionRect;
};

const IS_MAC = typeof navigator !== "undefined" && /mac/i.test(navigator.platform);
const MOD_LABEL = IS_MAC ? "⌘" : "Ctrl";

function focusInputAtEnd(id: string) {
  requestAnimationFrame(() => {
    const input = document.getElementById(id) as HTMLTextAreaElement | HTMLInputElement | null;
    if (!input) return;
    input.focus();
    const len = input.value.length;
    input.setSelectionRange(len, len);
  });
}

function readTranscriptSelection(container: HTMLElement | null): ActiveSelection | null {
  if (!container) return null;
  const selection = window.getSelection();
  if (!selection || selection.isCollapsed || selection.rangeCount === 0) return null;
  const text = selection.toString().trim();
  if (!text) return null;

  const { anchorNode, focusNode } = selection;
  if (!anchorNode || !focusNode) return null;
  if (!container.contains(anchorNode) || !container.contains(focusNode)) return null;

  const anchorEl =
    anchorNode.nodeType === Node.ELEMENT_NODE
      ? (anchorNode as HTMLElement)
      : anchorNode.parentElement;
  if (anchorEl?.closest("input, textarea, [contenteditable='true']")) return null;

  const range = selection.getRangeAt(0);
  const rects = range.getClientRects();
  const raw = rects.length > 0 ? rects[rects.length - 1] : range.getBoundingClientRect();
  if (raw.width === 0 && raw.height === 0) return null;

  return {
    text,
    rect: {
      top: raw.top,
      bottom: raw.bottom,
      left: raw.left,
      right: raw.right,
      width: raw.width,
      height: raw.height,
    },
  };
}

/**
 * Floating action bar anchored to the end of a completed text selection inside
 * the chat transcript (`Quote Ctrl+L` | `Side Question Ctrl+E`). Never appears
 * while the user is actively dragging a selection.
 */
export function SelectionPopover({
  containerRef,
}: {
  containerRef: RefObject<HTMLDivElement | null>;
}) {
  const { t } = useT();
  const [active, setActive] = useState<ActiveSelection | null>(null);
  const barRef = useRef<HTMLDivElement | null>(null);
  const draggingRef = useRef(false);
  const [coords, setCoords] = useState<{ top: number; left: number } | null>(null);

  const syncSelection = useCallback(() => {
    if (draggingRef.current) return;
    setActive(readTranscriptSelection(containerRef.current));
  }, [containerRef]);

  const clearSelection = useCallback(() => {
    window.getSelection()?.removeAllRanges();
    setActive(null);
  }, []);

  const handleQuote = useCallback(
    (text: string) => {
      useApp.getState().addComposerQuote(text);
      clearSelection();
      focusInputAtEnd("composer-input");
    },
    [clearSelection],
  );

  const handleSideQuestion = useCallback(
    (text: string) => {
      useApp.getState().openSideQuestionComposer(text);
      clearSelection();
      focusInputAtEnd("side-question-input");
    },
    [clearSelection],
  );

  useEffect(() => {
    let raf = 0;
    const scheduleSync = () => {
      cancelAnimationFrame(raf);
      raf = requestAnimationFrame(syncSelection);
    };
    const onMouseDown = (event: MouseEvent) => {
      const target = event.target as Node | null;
      if (target && barRef.current?.contains(target)) return;
      draggingRef.current = true;
      setActive(null);
    };
    const onMouseUp = (event: MouseEvent) => {
      const target = event.target as Node | null;
      if (target && barRef.current?.contains(target)) return;
      draggingRef.current = false;
      scheduleSync();
    };
    const onKeyUp = (event: KeyboardEvent) => {
      if (draggingRef.current) return;
      if (event.shiftKey || event.key === "Shift") {
        scheduleSync();
      }
    };
    const onSelectionChange = () => {
      // Only dismiss when selection clears; never reveal mid-drag.
      const selection = window.getSelection();
      if (!selection || selection.isCollapsed || !selection.toString().trim()) {
        setActive(null);
      }
    };
    const hideOnScroll = () => setActive(null);

    document.addEventListener("mousedown", onMouseDown);
    document.addEventListener("mouseup", onMouseUp);
    document.addEventListener("keyup", onKeyUp);
    document.addEventListener("selectionchange", onSelectionChange);
    window.addEventListener("resize", hideOnScroll);
    const container = containerRef.current;
    container?.addEventListener("scroll", hideOnScroll, { passive: true });

    return () => {
      cancelAnimationFrame(raf);
      document.removeEventListener("mousedown", onMouseDown);
      document.removeEventListener("mouseup", onMouseUp);
      document.removeEventListener("keyup", onKeyUp);
      document.removeEventListener("selectionchange", onSelectionChange);
      window.removeEventListener("resize", hideOnScroll);
      container?.removeEventListener("scroll", hideOnScroll);
    };
  }, [containerRef, syncSelection]);

  useEffect(() => {
    if (!active) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        clearSelection();
        return;
      }
      const mod = IS_MAC ? event.metaKey : event.ctrlKey;
      if (!mod || event.altKey || event.shiftKey) return;
      const key = event.key.toLowerCase();
      if (key === "l") {
        event.preventDefault();
        handleQuote(active.text);
      } else if (key === "e") {
        event.preventDefault();
        handleSideQuestion(active.text);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [active, clearSelection, handleQuote, handleSideQuestion]);

  useLayoutEffect(() => {
    if (!active) {
      setCoords(null);
      return;
    }
    const bar = barRef.current;
    const width = bar?.offsetWidth || 268;
    const height = bar?.offsetHeight || 34;
    setCoords(
      computePopoverPosition(
        active.rect,
        { width: window.innerWidth, height: window.innerHeight },
        { width, height },
      ),
    );
  }, [active, t]);

  if (!active) return null;

  return (
    <div
      ref={barRef}
      data-testid="selection-popover"
      role="toolbar"
      aria-label={t("selection.toolbarAria")}
      onMouseDown={(event) => event.preventDefault()}
      style={
        coords
          ? { top: coords.top, left: coords.left }
          : { top: active.rect.bottom + 8, left: active.rect.left, visibility: "hidden" }
      }
      className="fixed z-50 flex items-center overflow-hidden rounded-full border border-border bg-popover/95 shadow-lg backdrop-blur-sm"
    >
      <button
        type="button"
        onClick={() => handleQuote(active.text)}
        className="flex items-center gap-1.5 px-3 py-1.5 text-[0.8125rem] font-medium text-popover-foreground transition-colors hover:bg-accent"
      >
        <span>{t("selection.quote")}</span>
        <kbd className="font-mono text-[0.75rem] font-normal text-muted-foreground">
          {MOD_LABEL}+L
        </kbd>
      </button>
      <span className="h-4 w-px bg-border" aria-hidden="true" />
      <button
        type="button"
        onClick={() => handleSideQuestion(active.text)}
        className="flex items-center gap-1.5 px-3 py-1.5 text-[0.8125rem] font-medium text-popover-foreground transition-colors hover:bg-accent"
      >
        <span>{t("selection.sideQuestion")}</span>
        <kbd className="font-mono text-[0.75rem] font-normal text-muted-foreground">
          {MOD_LABEL}+E
        </kbd>
      </button>
    </div>
  );
}

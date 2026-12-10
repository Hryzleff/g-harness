import { useEffect, useRef, useState } from "react";
import { useT } from "@/lib/i18n";
import { cn } from "@/lib/utils";

/**
 * The drag strip on the inner edge of a resizable panel.
 *
 * It is 6 px wide and sits half outside the panel so the 1 px highlight lands
 * on the border instead of eating the content. Pointer events (not mouse
 * events) keep the drag alive when the cursor runs over the chat, and
 * `setPointerCapture` keeps every move routed here even after the pointer
 * leaves the element.
 */
export function PanelResizeHandle({
  side,
  label,
  width,
  testId,
  onResize,
  onReset,
}: {
  /** Which edge of the panel the handle lives on. */
  side: "left" | "right";
  label: string;
  /** The width the panel has right now: the drag starts from here. */
  width: number;
  testId: string;
  onResize: (next: number) => void;
  /** Double click: the panel returns to its default width. */
  onReset: () => void;
}) {
  const { t } = useT();
  const drag = useRef<{ pointerId: number; startX: number; startWidth: number } | null>(null);
  const [dragging, setDragging] = useState(false);
  // The width is read at pointer-down: a re-render mid-drag must not move the
  // origin, or the panel would accelerate away from the cursor.
  const currentWidth = useRef(width);
  currentWidth.current = width;

  const stop = () => {
    drag.current = null;
    setDragging(false);
    document.body.style.userSelect = "";
    document.body.style.cursor = "";
  };

  useEffect(() => {
    return () => {
      if (drag.current) {
        drag.current = null;
        document.body.style.userSelect = "";
        document.body.style.cursor = "";
      }
    };
  }, []);

  return (
    <div
      role="separator"
      aria-orientation="vertical"
      aria-label={label}
      title={t("resize.title", { label })}
      data-testid={testId}
      data-dragging={dragging ? "true" : "false"}
      className={cn(
        "group absolute inset-y-0 z-20 w-1.5 touch-none cursor-col-resize select-none",
        side === "right" ? "-right-[3px]" : "-left-[3px]",
      )}
      onPointerDown={(event) => {
        if (event.button !== 0) return;
        event.preventDefault();
        event.currentTarget.setPointerCapture(event.pointerId);
        drag.current = {
          pointerId: event.pointerId,
          startX: event.clientX,
          startWidth: currentWidth.current,
        };
        setDragging(true);
        document.body.style.userSelect = "none";
        document.body.style.cursor = "col-resize";
      }}
      onPointerMove={(event) => {
        const state = drag.current;
        if (!state || state.pointerId !== event.pointerId) return;
        const delta = event.clientX - state.startX;
        onResize(state.startWidth + (side === "right" ? delta : -delta));
      }}
      onPointerUp={(event) => {
        const state = drag.current;
        if (!state || state.pointerId !== event.pointerId) return;
        if (event.currentTarget.hasPointerCapture(state.pointerId)) {
          event.currentTarget.releasePointerCapture(state.pointerId);
        }
        stop();
      }}
      onPointerCancel={stop}
      onDoubleClick={onReset}
    >
      <div
        aria-hidden
        className={cn(
          "mx-auto h-full w-px transition-colors",
          dragging ? "bg-primary/60" : "bg-transparent group-hover:bg-primary/40",
        )}
      />
    </div>
  );
}

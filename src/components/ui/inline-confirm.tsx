import { useEffect, useRef, useState, type ReactNode } from "react";
import { cn } from "@/lib/utils";

function useArmed(timeoutMs = 4000) {
  const [armed, setArmed] = useState(false);
  const containerRef = useRef<HTMLSpanElement>(null);
  const timerRef = useRef<number | null>(null);

  useEffect(() => {
    if (!armed) return;
    timerRef.current = window.setTimeout(() => setArmed(false), timeoutMs);
    const onPointerDown = (event: PointerEvent) => {
      if (!containerRef.current?.contains(event.target as Node)) {
        setArmed(false);
      }
    };
    window.addEventListener("pointerdown", onPointerDown);
    return () => {
      if (timerRef.current) window.clearTimeout(timerRef.current);
      window.removeEventListener("pointerdown", onPointerDown);
    };
  }, [armed, timeoutMs]);

  return { armed, setArmed, containerRef };
}

export function InlineConfirmButton({
  onConfirm,
  children,
  className,
  confirmClassName,
  ariaLabel,
  title,
}: {
  onConfirm: () => void;
  children: ReactNode;
  className?: string;
  confirmClassName?: string;
  ariaLabel?: string;
  title?: string;
}) {
  const { armed, setArmed, containerRef } = useArmed();
  if (!armed) {
    return (
      <button
        type="button"
        onClick={(event) => {
          event.stopPropagation();
          setArmed(true);
        }}
        className={className}
        aria-label={ariaLabel}
        title={title}
      >
        {children}
      </button>
    );
  }
  return (
    <span ref={containerRef} className={cn("inline-flex items-center gap-1", confirmClassName)}>
      <span className="text-[9.5px] text-warning/90">Подтвердить?</span>
      <button
        type="button"
        onClick={(event) => {
          event.stopPropagation();
          onConfirm();
          setArmed(false);
        }}
        className="rounded bg-destructive/90 px-1.5 py-0.5 text-[9.5px] font-medium text-white hover:bg-destructive"
      >
        Да
      </button>
      <button
        type="button"
        onClick={(event) => {
          event.stopPropagation();
          setArmed(false);
        }}
        className="rounded px-1.5 py-0.5 text-[9.5px] text-muted-foreground hover:bg-accent hover:text-foreground"
      >
        Отмена
      </button>
    </span>
  );
}

export function ConfirmActions({
  onConfirm,
  onCancel,
  className,
}: {
  onConfirm: () => void;
  onCancel: () => void;
  className?: string;
}) {
  return (
    <span
      className={cn("inline-flex items-center gap-1 rounded border border-warning/25 bg-warning/10 px-1.5 py-0.5", className)}
    >
      <span className="text-[9.5px] text-warning/90">Подтвердить?</span>
      <button
        type="button"
        onClick={(event) => {
          event.stopPropagation();
          onConfirm();
        }}
        className="rounded bg-destructive/90 px-1.5 py-0.5 text-[9.5px] font-medium text-white hover:bg-destructive"
      >
        Да
      </button>
      <button
        type="button"
        onClick={(event) => {
          event.stopPropagation();
          onCancel();
        }}
        className="rounded px-1.5 py-0.5 text-[9.5px] text-muted-foreground hover:bg-accent hover:text-foreground"
      >
        Отмена
      </button>
    </span>
  );
}

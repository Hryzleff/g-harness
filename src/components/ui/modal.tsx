import * as DialogPrimitive from "@radix-ui/react-dialog";
import type { ReactNode } from "react";
import { cn } from "@/lib/utils";

/**
 * A small centred dialog for desktop prompts (rename, destructive confirm).
 * It shares the animation and overlay language of the side sheets so a prompt
 * never looks like a browser alert.
 */
export function Modal({
  open,
  onOpenChange,
  title,
  description,
  children,
  footer,
  className,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  description?: ReactNode;
  children?: ReactNode;
  footer?: ReactNode;
  className?: string;
}) {
  return (
    <DialogPrimitive.Root open={open} onOpenChange={onOpenChange}>
      <DialogPrimitive.Portal>
        <DialogPrimitive.Overlay className="fixed inset-0 z-[90] bg-black/50 backdrop-blur-[1.5px] animate-fade-in" />
        <DialogPrimitive.Content
          className={cn(
            "fixed left-1/2 top-1/2 z-[91] w-full max-w-[26rem] -translate-x-1/2 -translate-y-1/2 rounded-xl border border-border bg-card p-4 shadow-2xl shadow-black/30 outline-none animate-pop-in",
            className,
          )}
        >
          <DialogPrimitive.Title className="text-sm font-semibold text-foreground">
            {title}
          </DialogPrimitive.Title>
          {description ? (
            <DialogPrimitive.Description className="mt-1 text-[0.8125rem] leading-relaxed text-muted-foreground">
              {description}
            </DialogPrimitive.Description>
          ) : null}
          {children ? <div className="mt-3">{children}</div> : null}
          {footer ? <div className="mt-4 flex justify-end gap-1.5">{footer}</div> : null}
        </DialogPrimitive.Content>
      </DialogPrimitive.Portal>
    </DialogPrimitive.Root>
  );
}

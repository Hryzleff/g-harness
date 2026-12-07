import { cn } from "@/lib/utils";

export function LogoMark({ className }: { className?: string }) {
  return (
    <div
      className={cn(
        "relative flex size-8 shrink-0 items-center justify-center overflow-hidden rounded-[9px] bg-gradient-to-br from-[#4f7cff] via-[#5f6bf5] to-[#6d3fe0] text-white shadow-[inset_0_1px_0_oklch(1_0_0/0.35),0_2px_8px_-2px_oklch(0.5_0.15_270/0.6)]",
        className,
      )}
    >
      <span className="text-[13px] font-semibold leading-none tracking-[-0.04em]">G</span>
    </div>
  );
}

export function LogoWordmark() {
  return (
    <div className="min-w-0 leading-none">
      <div className="flex items-center gap-1.5">
        <span className="text-[13.5px] font-semibold tracking-[-0.015em] text-foreground">
          G Harness
        </span>
      </div>
      <div className="mt-1 text-[9.5px] font-medium uppercase tracking-[0.09em] text-muted-foreground/80">
        AI engineering harness
      </div>
    </div>
  );
}

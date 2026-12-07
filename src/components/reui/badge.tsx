import * as React from "react";
import { cva, type VariantProps } from "class-variance-authority";
import { cn } from "@/lib/utils";

/**
 * Badge adapted from the free @reui registry (radix-nova).
 * Variants are preserved; rendering is simplified to a span without Pro dependencies.
 */
const badgeVariants = cva(
  "inline-flex w-fit shrink-0 items-center justify-center gap-1 whitespace-nowrap rounded-md border border-transparent font-medium transition-colors [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*=size-])]:size-3",
  {
    variants: {
      variant: {
        default: "border-primary/25 bg-primary/12 text-primary",
        secondary: "border-border bg-secondary text-secondary-foreground",
        outline: "border-border bg-transparent text-muted-foreground",
        success: "border-success/25 bg-success/12 text-success",
        warning: "border-warning/25 bg-warning/12 text-warning",
        info: "border-info/25 bg-info/12 text-info",
        destructive: "border-destructive/25 bg-destructive/12 text-destructive",
        muted: "border-transparent bg-muted text-muted-foreground",
        invert: "border-transparent bg-foreground text-background",
      },
      size: {
        xs: "h-4 min-w-4 px-1 text-[9.5px] leading-none",
        sm: "h-[18px] min-w-4 px-1.5 text-[10px] leading-none",
        default: "h-5 min-w-5 px-1.5 text-[10.5px] leading-none",
        lg: "h-6 min-w-6 px-2 text-[11px] leading-none",
      },
      radius: {
        default: "rounded-md",
        full: "rounded-full",
      },
    },
    defaultVariants: {
      variant: "default",
      size: "default",
      radius: "default",
    },
  },
);

export interface BadgeProps
  extends React.HTMLAttributes<HTMLSpanElement>,
    VariantProps<typeof badgeVariants> {}

export function Badge({ className, variant, size, radius, ...props }: BadgeProps) {
  return (
    <span
      data-slot="badge"
      className={cn(badgeVariants({ variant, size, radius }), className)}
      {...props}
    />
  );
}

export { badgeVariants };

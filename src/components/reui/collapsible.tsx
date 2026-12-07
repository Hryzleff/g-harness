import * as CollapsiblePrimitive from "@radix-ui/react-collapsible";
import * as React from "react";

/**
 * ReUI Collapsible (radix-nova). Primitives are re-exported as-is; the wrapper
 * keeps the app independent from a specific registry version.
 */
export const Collapsible = CollapsiblePrimitive.Root;
export const CollapsibleTrigger = CollapsiblePrimitive.Trigger;
export const CollapsibleContent = React.forwardRef<
  React.ComponentRef<typeof CollapsiblePrimitive.Content>,
  React.ComponentPropsWithoutRef<typeof CollapsiblePrimitive.Content>
>((props, ref) => <CollapsiblePrimitive.Content ref={ref} {...props} />);
CollapsibleContent.displayName = "CollapsibleContent";

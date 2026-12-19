"use client";

import * as Tooltip from "@radix-ui/react-tooltip";
import { cn } from "@/components/kit";
import type { ProductId } from "@/lib/api/types";
import { PRODUCT_ICON, PRODUCT_LABEL } from "./products";

type Props = {
  products: ProductId[];
  selected: ProductId;
  onSelect: (product: ProductId) => void;
  collapsed: boolean;
};

/**
 * Lakehouse / AI switch at the top of the workspace sidebar, shown only
 * when the workspace has more than one product (business-spec
 * product_rules). Pressed state, icon and label tell the selection apart.
 */
export function ProductSwitcher({ products, selected, onSelect, collapsed }: Props) {
  return (
    <div role="group" aria-label="Product" className={cn("flex gap-0.5 rounded-lg bg-subtle p-0.5 ring-1 ring-inset ring-border/60", collapsed && "flex-col")}>
      {products.map((product) => {
        const Icon = PRODUCT_ICON[product];
        const active = product === selected;
        const button = (
          <button
            key={product}
            type="button"
            aria-pressed={active}
            aria-label={collapsed ? PRODUCT_LABEL[product] : undefined}
            onClick={() => onSelect(product)}
            className={cn(
              "flex h-7 flex-1 items-center justify-center gap-1.5 rounded-md px-2 text-xs font-medium transition-[color,background-color,box-shadow]",
              active ? "bg-surface text-ink shadow-segment" : "text-muted hover:bg-surface/60 hover:text-foreground",
            )}
          >
            <Icon aria-hidden className={cn("size-3.5 shrink-0", active && "text-accent")} />
            {collapsed ? null : PRODUCT_LABEL[product]}
          </button>
        );
        if (!collapsed) return button;
        return (
          <Tooltip.Root key={product}>
            <Tooltip.Trigger asChild>{button}</Tooltip.Trigger>
            <Tooltip.Portal>
              <Tooltip.Content side="right" sideOffset={8} className="z-50 rounded-md bg-ink px-2 py-1 text-xs font-medium text-surface">
                {PRODUCT_LABEL[product]}
              </Tooltip.Content>
            </Tooltip.Portal>
          </Tooltip.Root>
        );
      })}
    </div>
  );
}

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
    <div role="group" aria-label="Product" className={cn("flex gap-0.5 rounded-md border border-border bg-subtle p-0.5", collapsed && "flex-col")}>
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
              "flex h-7 flex-1 items-center justify-center gap-1.5 rounded px-2 text-xs",
              active ? "bg-surface font-semibold text-accent ring-1 ring-border" : "text-muted hover:text-foreground",
            )}
          >
            <Icon aria-hidden className="size-3.5 shrink-0" />
            {collapsed ? null : PRODUCT_LABEL[product]}
          </button>
        );
        if (!collapsed) return button;
        return (
          <Tooltip.Root key={product}>
            <Tooltip.Trigger asChild>{button}</Tooltip.Trigger>
            <Tooltip.Portal>
              <Tooltip.Content side="right" sideOffset={8} className="z-50 rounded bg-ink px-2 py-1 text-xs text-surface">
                {PRODUCT_LABEL[product]}
              </Tooltip.Content>
            </Tooltip.Portal>
          </Tooltip.Root>
        );
      })}
    </div>
  );
}

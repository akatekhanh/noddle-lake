"use client";

import { Check } from "lucide-react";
import { cn } from "@/components/kit";
import { contract } from "@/generated/contract";
import type { ProductId } from "@/lib/api/types";

const LABEL: Record<ProductId, string> = { lakehouse: "Lakehouse platform", ai: "AI platform" };
const ORDER: ProductId[] = ["lakehouse", "ai"];

function productText(id: ProductId): string {
  const text = contract.products.find((p) => p.id === id)?.text ?? "";
  return text.replace(/^[^-]+-\s*/, "");
}

type Props = { value: ProductId[]; onChange: (value: ProductId[]) => void; error?: string; id?: string };

/** What an account or workspace has when the server does not say (createAccount's default). */
export const DEFAULT_PRODUCTS: readonly ProductId[] = ["lakehouse", "ai"];

/** Multi-select of business-spec products (at least one), as checkboxes with what each adds. */
export function ProductsField({ value, onChange, error, id = "products" }: Props) {
  const toggle = (id: ProductId) => onChange(value.includes(id) ? value.filter((p) => p !== id) : ORDER.filter((p) => p === id || value.includes(p)));
  return (
    <fieldset className="flex flex-col gap-1.5" aria-describedby={error ? `${id}-error` : undefined}>
      <legend className="pb-1 text-xs font-medium text-foreground">Products</legend>
      {ORDER.map((id) => {
        const checked = value.includes(id);
        return (
          <label
            key={id}
            className={cn("flex cursor-pointer items-start gap-2 rounded-md border px-2.5 py-2", checked ? "border-accent" : "border-border hover:bg-subtle")}
          >
            <input type="checkbox" className="sr-only" checked={checked} onChange={() => toggle(id)} />
            <span aria-hidden className={cn("mt-0.5 flex size-4 shrink-0 items-center justify-center rounded border", checked ? "border-accent bg-accent" : "border-border bg-surface")}>
              {checked ? <Check className="size-3 text-surface" /> : null}
            </span>
            <span className="min-w-0">
              <span className="block text-[13px] font-medium text-ink">{LABEL[id]}</span>
              <span className="block text-xs text-muted">{productText(id)}</span>
            </span>
          </label>
        );
      })}
      {error ? (
        <p id={`${id}-error`} role="alert" className="text-xs text-destructive">
          {error}
        </p>
      ) : (
        <p className="text-xs text-muted">Catalog, identities, compute and audit are shared by every product.</p>
      )}
    </fieldset>
  );
}

export function productLabel(id: ProductId): string {
  return LABEL[id];
}

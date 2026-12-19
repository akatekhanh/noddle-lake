"use client";

import type { LucideIcon } from "lucide-react";
import { FilterChips as KitFilterChips } from "@/components/kit";

export type FilterChipOption<V extends string> = { value: V; label: string; count?: number | null; icon?: LucideIcon };

type Props<V extends string> = {
  "aria-label": string;
  options: FilterChipOption<V>[];
  /** The one selected value, or null for no filter. */
  value: V | null;
  onChange: (value: V | null) => void;
};

/** Single-choice quick filter over the kit FilterChips; null means "no filter". Keep the value in the URL. */
export function FilterChips<V extends string>({ options, value, onChange, ...aria }: Props<V>) {
  return (
    <KitFilterChips
      aria-label={aria["aria-label"]}
      mode="single"
      options={options.map((o) => ({ value: o.value, label: o.label, icon: o.icon, count: o.count ?? undefined }))}
      value={value ? [value] : []}
      onChange={(next) => onChange((next[0] as V | undefined) ?? null)}
    />
  );
}

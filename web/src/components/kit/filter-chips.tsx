"use client";

import { X } from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { cn } from "./cn";

export type FilterOption = {
  value: string;
  label: string;
  /** Server- or client-counted rows for this filter (real counts only). */
  count?: number;
  icon?: LucideIcon;
};

type Props = {
  "aria-label": string;
  options: FilterOption[];
  /** Selected values; an empty list means no filter. */
  value: readonly string[];
  onChange: (value: string[]) => void;
  /** single: picking one clears the others (status filters); multi: toggles. */
  mode?: "single" | "multi";
  /** Shows a "Clear" link while something is selected. */
  clearable?: boolean;
};

/** Toggle chips for quick filters (status, kind, owner). Wire to useUrlState with replace. */
export function FilterChips({ options, value, onChange, mode = "multi", clearable = true, ...aria }: Props) {
  const selected = new Set(value);
  const toggle = (option: string) => {
    if (mode === "single") onChange(selected.has(option) ? [] : [option]);
    else onChange(selected.has(option) ? value.filter((v) => v !== option) : [...value, option]);
  };
  return (
    <div role="group" aria-label={aria["aria-label"]} className="flex flex-wrap items-center gap-1">
      {options.map((option) => {
        const on = selected.has(option.value);
        const Icon = option.icon;
        return (
          <button
            key={option.value}
            type="button"
            aria-pressed={on}
            onClick={() => toggle(option.value)}
            className={cn(
              "inline-flex h-control-sm items-center gap-1.5 rounded-full border px-2.5 text-xs whitespace-nowrap transition-colors",
              on ? "border-accent/60 bg-accent-soft font-medium text-accent-strong" : "border-border bg-surface text-foreground shadow-xs hover:border-muted/40 hover:bg-subtle",
            )}
          >
            {Icon ? <Icon aria-hidden className={cn("size-3.5", on ? "text-accent" : "text-muted")} /> : null}
            {option.label}
            {option.count !== undefined ? (
              <span className={cn("num rounded-full px-1 text-2xs leading-4", on ? "bg-surface/70 text-accent-strong" : "bg-subtle text-muted")}>{option.count}</span>
            ) : null}
          </button>
        );
      })}
      {clearable && value.length > 0 ? (
        <button type="button" onClick={() => onChange([])} className="inline-flex h-control-sm items-center gap-1 rounded px-1.5 text-xs text-muted hover:text-ink">
          <X aria-hidden className="size-3" />
          Clear
        </button>
      ) : null}
    </div>
  );
}

"use client";

import type { LucideIcon } from "lucide-react";
import { useRef, type KeyboardEvent } from "react";
import { cn } from "./cn";

export type SegmentOption<V extends string = string> = {
  value: V;
  label: string;
  icon?: LucideIcon;
  /** Icon only; the label becomes the accessible name. */
  iconOnly?: boolean;
  disabled?: boolean;
};

type Props<V extends string> = {
  "aria-label": string;
  options: SegmentOption<V>[];
  value: V;
  onChange: (value: V) => void;
  size?: "sm" | "md";
  /** Stretch the segments over the full width. */
  fill?: boolean;
};

/** One choice out of 2-5 views (List / Matrix, Direct / Effective). Radio-group semantics, arrow keys move. */
export function SegmentedControl<V extends string>({ options, value, onChange, size = "md", fill = false, ...aria }: Props<V>) {
  const refs = useRef<(HTMLButtonElement | null)[]>([]);
  const enabled = options.filter((o) => !o.disabled);
  // One tab stop: the checked option, else the first enabled one.
  const tabStop = enabled.find((o) => o.value === value) ?? enabled[0];
  const onKeyDown = (event: KeyboardEvent) => {
    const step = event.key === "ArrowRight" || event.key === "ArrowDown" ? 1 : event.key === "ArrowLeft" || event.key === "ArrowUp" ? -1 : 0;
    if (!step || enabled.length === 0) return;
    event.preventDefault();
    const current = Math.max(0, enabled.findIndex((o) => o.value === value));
    const next = enabled[(current + step + enabled.length) % enabled.length]!;
    onChange(next.value);
    refs.current[options.indexOf(next)]?.focus();
  };
  return (
    <div
      role="radiogroup"
      aria-label={aria["aria-label"]}
      onKeyDown={onKeyDown}
      className={cn("inline-flex gap-0.5 rounded-lg bg-subtle p-0.5 ring-1 ring-inset ring-border/60", fill && "flex w-full")}
    >
      {options.map((option, index) => {
        const active = option.value === value;
        const Icon = option.icon;
        return (
          <button
            key={option.value}
            ref={(node) => {
              refs.current[index] = node;
            }}
            type="button"
            role="radio"
            aria-checked={active}
            aria-label={option.iconOnly ? option.label : undefined}
            title={option.iconOnly ? option.label : undefined}
            tabIndex={option === tabStop ? 0 : -1}
            disabled={option.disabled}
            onClick={() => onChange(option.value)}
            className={cn(
              "inline-flex items-center justify-center gap-1.5 rounded-md px-2.5 font-medium whitespace-nowrap transition-[color,background-color,box-shadow] disabled:opacity-50",
              size === "sm" ? "h-[22px] text-xs" : "h-6 text-xs",
              fill && "flex-1",
              active ? "bg-surface text-ink shadow-segment" : "text-muted hover:bg-surface/60 hover:text-foreground",
            )}
          >
            {Icon ? <Icon aria-hidden className={cn("size-3.5 shrink-0", active && "text-accent")} /> : null}
            {option.iconOnly ? null : option.label}
          </button>
        );
      })}
    </div>
  );
}

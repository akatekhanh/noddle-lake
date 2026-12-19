"use client";

import * as RadixSelect from "@radix-ui/react-select";
import { Check, ChevronDown } from "lucide-react";
import { cn } from "./cn";
import { focusRingClass, setsWidth } from "./input";

export type SelectOption = {
  value: string;
  label: string;
  disabled?: boolean;
  /** Short muted note after the label in the list (e.g. "default", a count). */
  hint?: string;
};

type Props = {
  value: string;
  onValueChange: (value: string) => void;
  options: SelectOption[];
  placeholder?: string;
  id?: string;
  "aria-label"?: string;
  size?: "sm" | "md";
  disabled?: boolean;
  className?: string;
};

export function Select({ value, onValueChange, options, placeholder, id, size = "md", disabled, className, ...aria }: Props) {
  return (
    <RadixSelect.Root value={value} onValueChange={onValueChange} disabled={disabled}>
      <RadixSelect.Trigger
        id={id}
        aria-label={aria["aria-label"]}
        className={cn(
          !setsWidth(className) && "w-full",
          "inline-flex items-center justify-between gap-2 rounded-md border border-border bg-surface px-2.5 text-left text-foreground shadow-xs transition-[border-color,box-shadow]",
          "hover:border-muted/40 data-[placeholder]:text-muted data-[state=open]:border-accent data-[state=open]:ring-[3px] data-[state=open]:ring-accent/15 disabled:opacity-60",
          focusRingClass,
          size === "sm" ? "h-7 text-xs" : "h-control text-body",
          className,
        )}
      >
        <RadixSelect.Value placeholder={placeholder} />
        <RadixSelect.Icon>
          <ChevronDown aria-hidden className="size-3.5 text-muted" />
        </RadixSelect.Icon>
      </RadixSelect.Trigger>
      <RadixSelect.Portal>
        <RadixSelect.Content
          position="popper"
          sideOffset={4}
          className="z-50 max-h-72 min-w-[var(--radix-select-trigger-width)] overflow-hidden rounded-lg border border-border bg-surface shadow-pop motion-safe:animate-pop-in"
        >
          <RadixSelect.Viewport className="p-1">
            {options.map((option) => (
              <RadixSelect.Item
                key={option.value}
                value={option.value}
                disabled={option.disabled}
                className="relative flex h-8 cursor-default items-center rounded-md pr-2 pl-7 text-body text-foreground outline-none select-none data-[disabled]:opacity-50 data-[highlighted]:bg-subtle data-[highlighted]:text-ink data-[state=checked]:font-medium"
              >
                <RadixSelect.ItemIndicator className="absolute left-2">
                  <Check aria-hidden className="size-3.5 text-accent" />
                </RadixSelect.ItemIndicator>
                <RadixSelect.ItemText>{option.label}</RadixSelect.ItemText>
                {option.hint ? <span className="ml-auto pl-3 text-2xs text-muted">{option.hint}</span> : null}
              </RadixSelect.Item>
            ))}
          </RadixSelect.Viewport>
        </RadixSelect.Content>
      </RadixSelect.Portal>
    </RadixSelect.Root>
  );
}

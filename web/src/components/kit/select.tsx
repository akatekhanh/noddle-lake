"use client";

import * as RadixSelect from "@radix-ui/react-select";
import { Check, ChevronDown } from "lucide-react";
import { cn } from "./cn";

export type SelectOption = { value: string; label: string; disabled?: boolean };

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
          "inline-flex w-full items-center justify-between gap-2 rounded-md border border-parchment bg-background px-2.5 text-left text-foreground",
          "focus:border-ochre focus:outline-none data-[placeholder]:text-muted disabled:opacity-60",
          size === "sm" ? "h-7 text-xs" : "h-8 text-[13px]",
          className,
        )}
      >
        <RadixSelect.Value placeholder={placeholder} />
        <RadixSelect.Icon>
          <ChevronDown aria-hidden className="size-3.5 text-ink/70" />
        </RadixSelect.Icon>
      </RadixSelect.Trigger>
      <RadixSelect.Portal>
        <RadixSelect.Content
          position="popper"
          sideOffset={4}
          className="z-50 max-h-72 min-w-[var(--radix-select-trigger-width)] overflow-hidden rounded-md border border-parchment bg-background shadow-pop"
        >
          <RadixSelect.Viewport className="p-1">
            {options.map((option) => (
              <RadixSelect.Item
                key={option.value}
                value={option.value}
                disabled={option.disabled}
                className="relative flex h-7 cursor-default items-center rounded pr-2 pl-6 text-[13px] outline-none select-none data-[disabled]:opacity-50 data-[highlighted]:bg-parchment"
              >
                <RadixSelect.ItemIndicator className="absolute left-1.5">
                  <Check aria-hidden className="size-3.5 text-ochre-deep" />
                </RadixSelect.ItemIndicator>
                <RadixSelect.ItemText>{option.label}</RadixSelect.ItemText>
              </RadixSelect.Item>
            ))}
          </RadixSelect.Viewport>
        </RadixSelect.Content>
      </RadixSelect.Portal>
    </RadixSelect.Root>
  );
}

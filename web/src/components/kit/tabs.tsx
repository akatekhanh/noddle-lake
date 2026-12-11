"use client";

import * as RadixTabs from "@radix-ui/react-tabs";
import type { ReactNode } from "react";

export type TabItem = { value: string; label: string; count?: number };

type Props = {
  value: string;
  /** Wire to useUrlState: switching a tab pushes history and clears child params. */
  onValueChange: (value: string) => void;
  items: TabItem[];
  "aria-label": string;
  children: ReactNode;
};

/** Underlined tab bar; panels are TabPanel children with matching values. */
export function Tabs({ value, onValueChange, items, children, ...aria }: Props) {
  return (
    <RadixTabs.Root value={value} onValueChange={onValueChange} activationMode="manual">
      <RadixTabs.List aria-label={aria["aria-label"]} className="mb-4 flex gap-4 overflow-x-auto border-b border-parchment">
        {items.map((item) => (
          <RadixTabs.Trigger
            key={item.value}
            value={item.value}
            className="-mb-px flex h-9 items-center gap-1.5 border-b-2 border-transparent text-[13px] whitespace-nowrap text-muted hover:text-foreground data-[state=active]:border-ochre data-[state=active]:font-medium data-[state=active]:text-ink"
          >
            {item.label}
            {item.count !== undefined ? (
              <span className="rounded bg-parchment px-1 text-[11px] text-foreground tabular-nums">{item.count}</span>
            ) : null}
          </RadixTabs.Trigger>
        ))}
      </RadixTabs.List>
      {children}
    </RadixTabs.Root>
  );
}

export function TabPanel({ value, children }: { value: string; children: ReactNode }) {
  return (
    <RadixTabs.Content value={value} className="focus:outline-none">
      {children}
    </RadixTabs.Content>
  );
}

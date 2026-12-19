"use client";

import * as RadixTabs from "@radix-ui/react-tabs";
import type { LucideIcon } from "lucide-react";
import type { ReactNode } from "react";
import { cn } from "./cn";

export type TabItem = {
  value: string;
  label: string;
  /** Real count shown after the label (rows, members, failures). */
  count?: number;
  icon?: LucideIcon;
  disabled?: boolean;
  /** Draws the count in destructive (e.g. failed checks); never for plain totals. */
  alert?: boolean;
};

type Props = {
  value: string;
  /** Wire to useUrlState: switching a tab pushes history and clears child params. */
  onValueChange: (value: string) => void;
  items: TabItem[];
  "aria-label": string;
  children: ReactNode;
  /** Controls at the right end of the tab bar (a filter, a view switch). */
  actions?: ReactNode;
  /** sm: 28px tabs for panels and slide-overs; md: 32px (default). */
  size?: "sm" | "md";
};

/** Underlined tab bar (accent underline, count pills); panels are TabPanel children with matching values. */
export function Tabs({ value, onValueChange, items, children, actions, size = "md", ...aria }: Props) {
  return (
    <RadixTabs.Root value={value} onValueChange={onValueChange} activationMode="manual">
      <div className={cn("flex items-end justify-between gap-3 border-b border-border", size === "sm" ? "mb-3" : "mb-4")}>
        <RadixTabs.List aria-label={aria["aria-label"]} className={cn("-mb-px flex min-w-0 overflow-x-auto", size === "sm" ? "gap-4" : "gap-5")}>
          {items.map((item) => (
            <RadixTabs.Trigger
              key={item.value}
              value={item.value}
              disabled={item.disabled}
              className={cn(
                "group/tab relative flex items-center gap-1.5 border-b-2 border-transparent font-medium whitespace-nowrap text-muted transition-colors",
                "hover:border-border hover:text-foreground disabled:pointer-events-none disabled:opacity-50",
                "focus-visible:outline-offset-[-2px] data-[state=active]:border-accent data-[state=active]:text-ink",
                size === "sm" ? "h-8 text-xs" : "h-9 text-body",
              )}
            >
              {item.icon ? <item.icon aria-hidden className="size-3.5 shrink-0 opacity-80 group-data-[state=active]/tab:text-accent group-data-[state=active]/tab:opacity-100" /> : null}
              {item.label}
              {item.count !== undefined ? (
                <span
                  className={cn(
                    "num min-w-5 rounded-full px-1.5 text-center text-2xs leading-4 font-medium",
                    item.alert ? "bg-destructive/10 text-destructive" : "bg-subtle text-muted group-data-[state=active]/tab:bg-ink/[0.07] group-data-[state=active]/tab:text-ink",
                  )}
                >
                  {item.count}
                </span>
              ) : null}
            </RadixTabs.Trigger>
          ))}
        </RadixTabs.List>
        {actions ? <div className="flex shrink-0 items-center gap-1.5 pb-1">{actions}</div> : null}
      </div>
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

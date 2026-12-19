"use client";

import { ArrowRight, History } from "lucide-react";
import Link from "next/link";
import { cn, IconTile, useConsoleRecent, type NavItem } from "@/components/kit";
import { RelativeTime } from "@/components/patterns";
import { quickActions } from "./start-blocks";

type Props = {
  /** The console's nav items (quick actions and the icons of recent items). */
  items: NavItem[];
  /** One short line per area id. */
  hints: Record<string, string>;
  /** Area ids left out of the quick actions (the landing area itself). */
  skip?: string[];
};

/**
 * A compact start band over the landing page of the account and platform
 * consoles (their roots redirect to a list, which sign-in flows rely on):
 * quick actions into the other areas and the last few pages opened in this
 * console on this browser. Real data only.
 */
export function ConsoleStart({ items, hints, skip = [] }: Props) {
  const recent = useConsoleRecent().slice(0, 4);
  const actions = quickActions(items, hints, skip);
  const iconOf = (area: string | undefined) => items.find((i) => i.id === area)?.icon ?? History;
  return (
    <div className="mx-auto w-full max-w-[1400px] px-4 pt-4 sm:px-6">
      <section aria-label="Start" className="grid gap-3 lg:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]">
        <div className="rounded-lg border border-border bg-surface p-3 shadow-card">
          <h2 className="caps mb-1.5 px-1">Quick actions</h2>
          <ul className="grid grid-cols-2 gap-1 sm:grid-cols-3">
            {actions.map((action) => (
              <li key={action.id} className="min-w-0">
                <Link
                  href={action.href}
                  title={action.hint}
                  className="group/sa flex h-9 items-center gap-2 rounded-md px-1.5 text-body text-foreground transition-colors hover:bg-subtle hover:text-ink"
                >
                  <IconTile icon={action.icon} size="sm" tone="subtle" className="transition-[background-color,color,box-shadow] group-hover/sa:bg-surface group-hover/sa:text-accent group-hover/sa:shadow-segment" />
                  <span className="min-w-0 flex-1 truncate font-medium">{action.label}</span>
                  <ArrowRight aria-hidden className="size-3 shrink-0 text-muted opacity-0 transition-opacity group-hover/sa:opacity-100" />
                </Link>
              </li>
            ))}
          </ul>
        </div>
        {/* With nothing to show yet, phones skip the recent block (it only says how it fills). */}
        <div className={cn("min-w-0 flex-col rounded-lg border border-border bg-surface p-3 shadow-card", recent.length === 0 ? "hidden lg:flex" : "flex")}>
          <h2 className="caps mb-1.5 px-1">Jump back in</h2>
          {recent.length === 0 ? (
            <p className="flex flex-1 items-center gap-2 px-1 text-xs text-muted">
              <History aria-hidden className="size-3.5 shrink-0" />
              Pages and objects you open in this console show up here, on this browser.
            </p>
          ) : (
            <ul className="flex flex-col gap-0.5">
              {recent.map((item) => (
                <li key={item.href} className="min-w-0">
                  <Link href={item.href} className="group/rc flex h-8 items-center gap-2 rounded-md px-1.5 text-body transition-colors hover:bg-subtle">
                    <IconTile icon={iconOf(item.area)} size="xs" tone="subtle" />
                    <span className="min-w-0 flex-1 truncate text-foreground group-hover/rc:text-ink">{item.label}</span>
                    <RelativeTime ms={item.at} className="shrink-0 text-xs text-muted tabular-nums" />
                  </Link>
                </li>
              ))}
            </ul>
          )}
        </div>
      </section>
    </div>
  );
}

"use client";

import { ArrowRight, History } from "lucide-react";
import Link from "next/link";
import { Card, cn, EmptyState, IconTile, type NavItem, type RecentItem } from "@/components/kit";
import { RelativeTime } from "@/components/patterns";

/** One quick action of a start page: a console area with a short line. */
export type QuickAction = { id: string; label: string; href: string; icon: NavItem["icon"]; hint?: string };

/** Quick actions from nav items and a hint table (areas without a hint still show). */
export function quickActions(items: NavItem[], hints: Record<string, string>, skip: string[] = []): QuickAction[] {
  return items.filter((item) => !skip.includes(item.id)).map((item) => ({ id: item.id, label: item.label, href: item.href, icon: item.icon, hint: hints[item.id] }));
}

/** Grid of link tiles (icon tile, label, one line); a tile lifts on hover. */
export function QuickActions({ actions, label, columns = 4 }: { actions: QuickAction[]; label: string; columns?: 3 | 4 }) {
  return (
    <nav aria-label={label}>
      <ul className={cn("grid gap-2.5 sm:grid-cols-2", columns === 4 ? "lg:grid-cols-3 xl:grid-cols-4" : "lg:grid-cols-3")}>
        {actions.map((action) => (
          <li key={action.id}>
            <Link
              href={action.href}
              className="group/qa flex h-full items-center gap-3 rounded-lg border border-border bg-surface px-3 py-2.5 shadow-card transition-[box-shadow,border-color] hover:border-muted/40 hover:shadow-raised"
            >
              <IconTile icon={action.icon} size="lg" tone="subtle" className="transition-colors group-hover/qa:text-accent" />
              <span className="min-w-0 flex-1">
                <span className="block truncate text-body font-semibold tracking-tight text-ink">{action.label}</span>
                {action.hint ? <span className="block text-xs leading-4 text-muted">{action.hint}</span> : null}
              </span>
              <ArrowRight aria-hidden className="size-3.5 shrink-0 -translate-x-1 text-muted opacity-0 transition-[opacity,transform] group-hover/qa:translate-x-0 group-hover/qa:opacity-100" />
            </Link>
          </li>
        ))}
      </ul>
    </nav>
  );
}

type RecentProps = {
  items: RecentItem[];
  /** Icon of a recent item's area (nav item id), if the console knows it. */
  iconOf: (area: string | undefined) => NavItem["icon"] | undefined;
  /** At most this many rows (default 6). */
  limit?: number;
  className?: string;
};

/** "Jump back in": the console's recently opened pages and objects, newest first (this browser only). */
export function RecentCard({ items, iconOf, limit = 6, className }: RecentProps) {
  const shown = items.slice(0, limit);
  return (
    <Card title="Jump back in" icon={History} count={shown.length || undefined} flush className={className}>
      {shown.length === 0 ? (
        <EmptyState kind="no-data" compact icon={History} title="Nothing opened yet" description="Pages and objects you open in this console show up here, on this browser." />
      ) : (
        <ul className="divide-y divide-border/70">
          {shown.map((item) => {
            const Icon = iconOf(item.area) ?? History;
            return (
              <li key={item.href}>
                <Link href={item.href} className="group/recent flex h-11 items-center gap-3 px-4 transition-colors hover:bg-subtle/70">
                  <IconTile icon={Icon} size="sm" tone="subtle" />
                  <span className="min-w-0 flex-1 truncate text-body font-medium text-foreground group-hover/recent:text-ink">{item.label}</span>
                  {item.kind ? <span className="hidden shrink-0 rounded-full bg-subtle px-1.5 text-2xs leading-4 text-muted sm:inline">{item.kind}</span> : null}
                  <RelativeTime ms={item.at} className="w-16 shrink-0 text-right text-xs text-muted tabular-nums" />
                </Link>
              </li>
            );
          })}
        </ul>
      )}
    </Card>
  );
}

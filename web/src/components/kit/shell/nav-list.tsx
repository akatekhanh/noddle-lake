"use client";

import Link from "next/link";
import { usePathname } from "next/navigation";
import { cn } from "../cn";
import { Tooltip } from "../tooltip";
import { isActiveHref, type NavItem } from "./types";

type Props = { items: NavItem[]; collapsed: boolean; onNavigate?: () => void };

/** The item whose href is the longest prefix of the path (nested areas win over their parent). */
export function activeNavItem(items: NavItem[], pathname: string): NavItem | undefined {
  return items.filter((item) => isActiveHref(item.href, pathname)).sort((a, b) => b.href.length - a.href.length)[0];
}

/** Grouped area links in registry order; collapsed shows icons with tooltips. */
export function NavList({ items, collapsed, onNavigate }: Props) {
  const pathname = usePathname() ?? "";
  const active = activeNavItem(items, pathname);
  const groups = [...new Set(items.map((item) => item.group))];
  return (
    <nav aria-label="Areas" className={cn("flex flex-col gap-4", collapsed ? "px-2" : "px-2.5")}>
      {groups.map((group, index) => (
        <div key={group || `group-${index}`}>
          {/* An empty group name (e.g. a Home link) has no caption. */}
          {!group ? null : collapsed ? (
            index > 0 ? <div aria-hidden className="mx-1.5 mb-2 border-t border-border" /> : null
          ) : (
            <div className="caps px-2 pb-1.5 text-[10.5px] tracking-[0.08em]">{group}</div>
          )}
          <ul className="flex flex-col gap-0.5">
            {items
              .filter((item) => item.group === group)
              .map((item) => (
                <li key={item.id}>
                  <NavLink item={item} active={item === active} collapsed={collapsed} onNavigate={onNavigate} />
                </li>
              ))}
          </ul>
        </div>
      ))}
    </nav>
  );
}

function NavLink({ item, active, collapsed, onNavigate }: { item: NavItem; active: boolean; collapsed: boolean; onNavigate?: () => void }) {
  const Icon = item.icon;
  const link = (
    <Link
      href={item.href}
      onClick={onNavigate}
      aria-current={active ? "page" : undefined}
      aria-label={collapsed ? item.label : undefined}
      className={cn(
        "group/nav relative flex h-8 items-center gap-2.5 rounded-lg text-body transition-colors",
        collapsed ? "justify-center px-0" : "px-1",
        active ? "bg-accent-soft font-medium text-ink" : "text-foreground hover:bg-subtle hover:text-ink",
      )}
    >
      {/* The icon sits in a small tile: soft grey at rest, lifted on hover, accent when active (ui.rules: active nav uses accent). */}
      <span
        aria-hidden
        className={cn(
          "flex size-6 shrink-0 items-center justify-center rounded-md transition-[background-color,color,box-shadow]",
          active ? "bg-accent text-surface shadow-xs" : "bg-subtle text-muted group-hover/nav:bg-surface group-hover/nav:text-ink group-hover/nav:shadow-segment",
        )}
      >
        <Icon aria-hidden className="size-[15px] shrink-0" />
      </span>
      {collapsed ? null : <span className="truncate">{item.label}</span>}
    </Link>
  );
  if (!collapsed) return link;
  return (
    <Tooltip content={item.label} side="right">
      {link}
    </Tooltip>
  );
}

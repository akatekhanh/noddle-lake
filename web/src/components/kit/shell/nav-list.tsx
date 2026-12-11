"use client";

import * as Tooltip from "@radix-ui/react-tooltip";
import Link from "next/link";
import { usePathname } from "next/navigation";
import { cn } from "../cn";
import { isActiveHref, type NavItem } from "./types";

type Props = { items: NavItem[]; collapsed: boolean; onNavigate?: () => void };

/** Grouped area links in registry order; collapsed shows icons with tooltips. */
export function NavList({ items, collapsed, onNavigate }: Props) {
  const pathname = usePathname();
  const groups = [...new Set(items.map((item) => item.group))];
  return (
    <nav aria-label="Areas" className="flex flex-col gap-4 px-2">
      {groups.map((group) => (
        <div key={group}>
          {collapsed ? (
            <div aria-hidden className="mx-2 mb-1 border-t border-parchment" />
          ) : (
            <div className="px-2 pb-1 text-[10px] font-semibold tracking-wider text-muted uppercase">{group}</div>
          )}
          <ul className="flex flex-col gap-0.5">
            {items
              .filter((item) => item.group === group)
              .map((item) => (
                <li key={item.id}>
                  <NavLink item={item} active={isActiveHref(item.href, pathname)} collapsed={collapsed} onNavigate={onNavigate} />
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
        "relative flex h-7 items-center gap-2 rounded-md px-2 text-[12.5px] text-foreground hover:bg-parchment",
        active && "bg-parchment font-medium text-ink",
        collapsed && "justify-center",
      )}
    >
      {active ? <span aria-hidden className="absolute top-1 bottom-1 left-0 w-0.5 rounded bg-ochre" /> : null}
      <Icon aria-hidden className={cn("size-4 shrink-0", active ? "text-ochre-deep" : "text-ink")} />
      {collapsed ? null : <span className="truncate">{item.label}</span>}
    </Link>
  );
  if (!collapsed) return link;
  return (
    <Tooltip.Root>
      <Tooltip.Trigger asChild>{link}</Tooltip.Trigger>
      <Tooltip.Portal>
        <Tooltip.Content side="right" sideOffset={8} className="z-50 rounded bg-ink px-2 py-1 text-xs text-background">
          {item.label}
        </Tooltip.Content>
      </Tooltip.Portal>
    </Tooltip.Root>
  );
}

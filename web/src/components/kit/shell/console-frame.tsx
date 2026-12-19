"use client";

import { PanelLeft } from "lucide-react";
import { usePathname } from "next/navigation";
import { useCallback, useEffect, useMemo, useState, type ReactNode } from "react";
import { cn } from "../cn";
import { TooltipProvider } from "../tooltip";
import { CommandPalette, CommandPaletteContext, type CommandItem } from "./command-palette";
import { MobileNav } from "./mobile-nav";
import { activeNavItem } from "./nav-list";
import { recordRecent, RecentScopeContext, useRecentItems } from "./recent-items";
import { Sidebar } from "./sidebar";
import { TopBar } from "./top-bar";
import type { NavItem } from "./types";
import { usePersistentFlag } from "./use-persistent-flag";

type Props = {
  /** Shown under the product name ("Account console", the workspace name...). */
  consoleName: string;
  items: NavItem[];
  /** Optional block at the sidebar's foot (older layout: switcher and user menu). */
  footer?: (collapsed: boolean) => ReactNode;
  /** Optional control under the brand row, on desktop and in the mobile drawer. */
  header?: (collapsed: boolean) => ReactNode;
  /** Top bar, left: a ConsoleSwitcher with variant="topbar"; the console name when absent. */
  switcher?: ReactNode;
  /** Top bar, right: a UserMenu with variant="topbar". */
  user?: ReactNode;
  /** Extra command palette entries (switch targets, sign out...); the nav is always in. */
  commands?: CommandItem[];
  /** localStorage scope of the recent items (console + account + principal + workspace). */
  recentScope?: string;
  /** The brand mark links here (the console's start page). */
  homeHref?: string;
  children: ReactNode;
};

/** Every path under an area's root, labelled from the nav ("Catalog / main / sales"). */
function describePath(items: NavItem[], pathname: string) {
  const item = activeNavItem(items, pathname);
  if (!item || pathname === item.href) return null;
  const rest = pathname
    .slice(item.href.length)
    .split("/")
    .filter(Boolean)
    .map((segment) => {
      try {
        return decodeURIComponent(segment);
      } catch {
        return segment;
      }
    });
  return { href: pathname, label: [item.label, ...rest].join(" / "), area: item.id };
}

/**
 * The frame every console uses: collapsible grouped sidebar (persisted,
 * tooltips when collapsed), a slim top bar (switcher, Cmd/Ctrl+K palette,
 * user menu), mobile drawer, skip link, and <main> as the single scroll
 * container, so sticky table headers and explorer panes stick to it. Pages
 * choose their canvas: <PageBody> (padded) or a full-bleed layout.
 */
export function ConsoleFrame({ consoleName, items, footer, header, switcher, user, commands = [], recentScope, homeHref, children }: Props) {
  const [collapsed, setCollapsed] = usePersistentFlag("lake.sidebar.collapsed");
  const [paletteOpen, setPaletteOpen] = useState(false);
  const scope = recentScope ?? consoleName;
  const recent = useRecentItems(scope);
  const pathname = usePathname() ?? "";

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && !event.altKey && event.key.toLowerCase() === "k") {
        event.preventDefault();
        setPaletteOpen((open) => !open);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  useEffect(() => {
    const entry = describePath(items, pathname);
    // weak: a label a page recorded for this path (useRecordRecent) is kept.
    if (entry) recordRecent(scope, entry, { weak: true });
  }, [items, pathname, scope]);

  const toggle = useCallback(() => setCollapsed(!collapsed), [collapsed, setCollapsed]);
  const paletteItems = useMemo<CommandItem[]>(
    () => [
      // Same order as the sidebar: grouped, groups in first-seen order.
      ...[...new Set(items.map((item) => item.group))].flatMap((group) => items.filter((item) => item.group === group)).map((item) => ({ id: `nav:${item.id}`, label: item.label, group: "Go to", href: item.href, icon: item.icon, hint: item.group })),
      ...commands,
      { id: "frame:sidebar", label: collapsed ? "Expand sidebar" : "Collapse sidebar", group: "Actions", icon: PanelLeft, onSelect: toggle },
    ],
    [items, commands, collapsed, toggle],
  );
  const areaIcon = useCallback((area: string | undefined) => items.find((i) => i.id === area)?.icon, [items]);
  const api = useMemo(() => ({ open: () => setPaletteOpen(true) }), []);

  return (
    <TooltipProvider>
      <CommandPaletteContext.Provider value={api}>
        <RecentScopeContext.Provider value={scope}>
          <div className="flex h-dvh overflow-hidden bg-background">
            <a
              href="#main"
              className="sr-only focus:not-sr-only focus:fixed focus:top-2 focus:left-2 focus:z-[80] focus:rounded focus:bg-accent focus:px-3 focus:py-1.5 focus:text-surface"
            >
              Skip to content
            </a>
            <aside
              aria-label="Sidebar"
              className={cn("hidden shrink-0 border-r border-border transition-[width] duration-150 md:block", collapsed ? "w-[52px]" : "w-[224px]")}
            >
              <Sidebar consoleName={consoleName} items={items} footer={footer} header={header} collapsed={collapsed} onToggle={toggle} homeHref={homeHref} />
            </aside>
            <div className="flex min-w-0 flex-1 flex-col">
              <TopBar
                consoleName={consoleName}
                mobileNav={<MobileNav consoleName={consoleName} items={items} footer={footer} header={header} homeHref={homeHref} />}
                switcher={switcher}
                user={user}
                onSearch={() => setPaletteOpen(true)}
              />
              <main id="main" tabIndex={-1} className="min-h-0 flex-1 overflow-y-auto focus:outline-none">
                {children}
              </main>
            </div>
          </div>
          <CommandPalette open={paletteOpen} onOpenChange={setPaletteOpen} items={paletteItems} recent={recent} areaIcon={areaIcon} />
        </RecentScopeContext.Provider>
      </CommandPaletteContext.Provider>
    </TooltipProvider>
  );
}

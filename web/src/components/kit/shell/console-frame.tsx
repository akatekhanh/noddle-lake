"use client";

import * as Tooltip from "@radix-ui/react-tooltip";
import type { ReactNode } from "react";
import { cn } from "../cn";
import { MobileNav } from "./mobile-nav";
import { Sidebar } from "./sidebar";
import type { NavItem } from "./types";
import { usePersistentFlag } from "./use-persistent-flag";

type Props = {
  /** Shown under the product name ("Account console", the workspace name...). */
  consoleName: string;
  items: NavItem[];
  footer: (collapsed: boolean) => ReactNode;
  /** Optional control under the brand row, on desktop and in the mobile drawer. */
  header?: (collapsed: boolean) => ReactNode;
  children: ReactNode;
};

/**
 * The frame every console uses: collapsible grouped sidebar (persisted),
 * mobile drawer, and <main> as the single scroll container, so sticky table
 * headers and explorer panes stick to it. Pages choose their canvas:
 * <PageBody> (padded) or a full-bleed layout.
 */
export function ConsoleFrame({ consoleName, items, footer, header, children }: Props) {
  const [collapsed, setCollapsed] = usePersistentFlag("lake.sidebar.collapsed");
  return (
    <Tooltip.Provider delayDuration={300}>
      <div className="flex h-dvh overflow-hidden bg-background">
        <a
          href="#main"
          className="sr-only focus:not-sr-only focus:fixed focus:top-2 focus:left-2 focus:z-50 focus:rounded focus:bg-accent focus:px-3 focus:py-1.5 focus:text-surface"
        >
          Skip to content
        </a>
        <aside aria-label="Sidebar" className={cn("hidden shrink-0 border-r border-border md:block", collapsed ? "w-[52px]" : "w-[216px]")}>
          <Sidebar consoleName={consoleName} items={items} footer={footer} header={header} collapsed={collapsed} onToggle={() => setCollapsed(!collapsed)} />
        </aside>
        <div className="flex min-w-0 flex-1 flex-col">
          <MobileNav consoleName={consoleName} items={items} footer={footer} header={header} />
          <main id="main" className="min-h-0 flex-1 overflow-y-auto">
            {children}
          </main>
        </div>
      </div>
    </Tooltip.Provider>
  );
}

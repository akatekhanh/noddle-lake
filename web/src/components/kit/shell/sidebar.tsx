"use client";

import { PanelLeftClose, PanelLeftOpen } from "lucide-react";
import type { ReactNode } from "react";
import { Button } from "../button";
import { cn } from "../cn";
import { BrandMark } from "./brand-mark";
import { NavList } from "./nav-list";
import type { NavItem } from "./types";

type Props = {
  consoleName: string;
  items: NavItem[];
  /** Optional block at the bottom (older consoles put the switcher and user menu here). */
  footer?: (collapsed: boolean) => ReactNode;
  /** Optional control under the brand row (e.g. the workspace console's product switcher). */
  header?: (collapsed: boolean) => ReactNode;
  collapsed: boolean;
  onToggle?: () => void;
  /** Called after a nav link is followed (closes the mobile drawer). */
  onNavigate?: () => void;
  /** The brand mark links here (the console's start page). */
  homeHref?: string;
};

export function Sidebar({ consoleName, items, footer, header, collapsed, onToggle, onNavigate, homeHref }: Props) {
  return (
    <div className="flex h-full flex-col bg-surface">
      <div className={cn("flex h-topbar shrink-0 items-center", collapsed ? "justify-center" : "px-3.5")}>
        <BrandMark collapsed={collapsed} console={consoleName} href={homeHref} />
      </div>
      {header ? <div className={cn("shrink-0 pt-1.5 pb-1", collapsed ? "px-2" : "px-2.5")}>{header(collapsed)}</div> : null}
      <div className="min-h-0 flex-1 overflow-y-auto py-3">
        <NavList items={items} collapsed={collapsed} onNavigate={onNavigate} />
      </div>
      {footer ? <div className={cn("flex shrink-0 flex-col gap-1 pb-2", collapsed ? "px-2" : "px-2.5")}>{footer(collapsed)}</div> : null}
      {onToggle ? (
        <div className={cn("flex h-11 shrink-0 items-center border-t border-border", collapsed ? "justify-center" : "px-2.5")}>
          <Button
            variant="ghost"
            size="sm"
            iconOnly
            icon={collapsed ? PanelLeftOpen : PanelLeftClose}
            aria-label={collapsed ? "Expand sidebar" : "Collapse sidebar"}
            tooltip={collapsed ? "Expand sidebar" : "Collapse sidebar"}
            onClick={onToggle}
          />
        </div>
      ) : null}
    </div>
  );
}

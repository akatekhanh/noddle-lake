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
  /** Switcher and user menu at the bottom; receives the collapsed state. */
  footer: (collapsed: boolean) => ReactNode;
  /** Optional control under the brand row (e.g. the workspace console's product switcher). */
  header?: (collapsed: boolean) => ReactNode;
  collapsed: boolean;
  onToggle?: () => void;
  /** Called after a nav link is followed (closes the mobile drawer). */
  onNavigate?: () => void;
};

export function Sidebar({ consoleName, items, footer, header, collapsed, onToggle, onNavigate }: Props) {
  return (
    <div className="group/sidebar flex h-full flex-col gap-4 bg-surface py-3">
      <div className={cn("flex min-h-7 items-center justify-between gap-1 px-3", collapsed && "justify-center px-0")}>
        <BrandMark collapsed={collapsed} console={consoleName} />
        {onToggle && !collapsed ? (
          <Button
            variant="ghost"
            size="sm"
            iconOnly
            icon={PanelLeftClose}
            aria-label="Collapse sidebar"
            onClick={onToggle}
            className="opacity-0 group-hover/sidebar:opacity-100 focus-visible:opacity-100"
          />
        ) : null}
      </div>
      {header ? <div className={cn("px-2", collapsed && "px-1.5")}>{header(collapsed)}</div> : null}
      <div className="min-h-0 flex-1 overflow-y-auto">
        <NavList items={items} collapsed={collapsed} onNavigate={onNavigate} />
      </div>
      <div className="flex flex-col gap-1 px-2">
        {onToggle && collapsed ? (
          <Button variant="ghost" size="sm" iconOnly icon={PanelLeftOpen} aria-label="Expand sidebar" onClick={onToggle} className="mx-auto" />
        ) : null}
        {footer(collapsed)}
      </div>
    </div>
  );
}

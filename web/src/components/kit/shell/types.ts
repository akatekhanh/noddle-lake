import type { LucideIcon } from "lucide-react";

/** One sidebar link. Each console builds these from its own area registry. */
export type NavItem = { id: string; label: string; href: string; icon: LucideIcon; group: string };

/** One entry of the console switcher (a workspace, or the account console). */
export type SwitchTarget = {
  id: string;
  label: string;
  href: string;
  current: boolean;
  group: string;
  /** Short note after the label, e.g. the caller's level in a workspace. */
  hint?: string;
};

export function isActiveHref(href: string, pathname: string): boolean {
  return pathname === href || pathname.startsWith(`${href}/`);
}

/**
 * One area of a console: an entry in that console's registry
 * (src/consoles/<console>/areas.ts). `path` is relative to the console root.
 */
export type ConsoleArea<Id extends string = string> = {
  id: Id;
  label: string;
  path: string;
  icon: LucideIcon;
  group: string;
  /** full-bleed: the page owns its left edge (explorer panes); padded: list/admin pages in <PageBody>. */
  layout: "full-bleed" | "padded";
  /** false while the area renders the "being built" placeholder. */
  ready: boolean;
};

export function navItems(areas: ConsoleArea[], root: string): NavItem[] {
  return areas.map((area) => ({ id: area.id, label: area.label, href: `${root}/${area.path}`, icon: area.icon, group: area.group }));
}

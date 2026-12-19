"use client";

import * as Menu from "@radix-ui/react-dropdown-menu";
import { Building2, Check, ChevronsUpDown, LayoutDashboard, type LucideIcon } from "lucide-react";
import Link from "next/link";
import { cn } from "../cn";
import { InitialsTile } from "../icon-tile";
import type { SwitchTarget } from "./types";

type Props = {
  /** Small caption above the current name, e.g. "Workspace". */
  caption: string;
  current: string;
  targets: SwitchTarget[];
  /** Sidebar variant only: icon-only trigger. */
  collapsed?: boolean;
  /** sidebar: bordered block at the sidebar's foot; topbar: slim trigger in the top bar. */
  variant?: "sidebar" | "topbar";
  icon?: LucideIcon;
  /** Top bar: draw the current name's initials in an ink tile instead of the icon (a workspace). */
  tile?: "icon" | "initials";
};

/** Moves between the caller's workspaces and, for account admins, the account console. */
export function ConsoleSwitcher({ caption, current, targets, collapsed = false, variant = "sidebar", icon: Icon = Building2, tile = "icon" }: Props) {
  const groups = [...new Set(targets.map((t) => t.group))];
  const topbar = variant === "topbar";
  return (
    <Menu.Root>
      <Menu.Trigger
        aria-label={`${caption}: ${current}`}
        className={cn(
          "flex min-w-0 items-center gap-2 rounded-md text-left",
          topbar
            ? "h-9 max-w-[min(20rem,55vw)] py-1 pr-2 pl-1 transition-colors hover:bg-subtle data-[state=open]:bg-subtle"
            : cn("h-9 w-full border border-border bg-surface hover:bg-subtle", collapsed ? "justify-center px-0" : "px-2"),
        )}
      >
        {topbar ? (
          <>
            {tile === "initials" ? (
              <InitialsTile label={current} size="md" tone="ink" />
            ) : (
              <span className="flex size-7 shrink-0 items-center justify-center rounded-md border border-border bg-surface shadow-xs">
                <Icon aria-hidden className="size-3.5 text-ink" />
              </span>
            )}
            <span className="flex min-w-0 flex-col leading-none">
              <span className="hidden text-[10px] leading-3 font-medium tracking-wider text-muted uppercase sm:block">{caption}</span>
              <span className="truncate text-body leading-5 font-semibold tracking-tight text-ink">{current}</span>
            </span>
            <ChevronsUpDown aria-hidden className="size-3.5 shrink-0 text-muted" />
          </>
        ) : (
          <>
            <Icon aria-hidden className="size-4 shrink-0 text-ink" />
            {collapsed ? null : (
              <>
                <span className="min-w-0 flex-1">
                  <span className="block text-[10px] tracking-wider text-muted uppercase">{caption}</span>
                  <span className="block truncate text-xs font-medium text-ink">{current}</span>
                </span>
                <ChevronsUpDown aria-hidden className="size-3.5 text-ink/60" />
              </>
            )}
          </>
        )}
      </Menu.Trigger>
      <Menu.Portal>
        <Menu.Content
          side={topbar ? "bottom" : "top"}
          align="start"
          sideOffset={6}
          className="z-50 max-h-80 min-w-64 overflow-y-auto rounded-lg border border-border bg-surface p-1 shadow-pop motion-safe:animate-pop-in"
        >
          {groups.map((group, index) => (
            <Menu.Group key={group}>
              {index > 0 ? <Menu.Separator className="-mx-1 my-1 h-px bg-border" /> : null}
              <Menu.Label className="caps px-2 pt-1.5 pb-1">{group}</Menu.Label>
              {targets
                .filter((t) => t.group === group)
                .map((target) => (
                  <Menu.Item key={target.id} asChild>
                    <Link
                      href={target.href}
                      aria-current={target.current ? "page" : undefined}
                      className="flex h-8 cursor-default items-center gap-2.5 rounded-md px-2 text-body text-foreground outline-none data-[highlighted]:bg-subtle"
                    >
                      {target.id === "account" ? (
                        <span aria-hidden className="flex size-5 shrink-0 items-center justify-center rounded-[5px] border border-border bg-surface">
                          <LayoutDashboard className="size-3 text-ink" />
                        </span>
                      ) : (
                        <InitialsTile label={target.label} size="xs" tone={target.current ? "ink" : "subtle"} />
                      )}
                      <span className={cn("min-w-0 flex-1 truncate", target.current && "font-medium text-ink")}>{target.label}</span>
                      {target.hint ? <span className="rounded-full bg-subtle px-1.5 text-2xs leading-4 text-muted">{target.hint}</span> : null}
                      <Check aria-hidden className={cn("size-3.5 shrink-0 text-accent", !target.current && "invisible")} />
                    </Link>
                  </Menu.Item>
                ))}
            </Menu.Group>
          ))}
        </Menu.Content>
      </Menu.Portal>
    </Menu.Root>
  );
}

"use client";

import * as Menu from "@radix-ui/react-dropdown-menu";
import { Check, ChevronsUpDown, Building2 } from "lucide-react";
import Link from "next/link";
import { cn } from "../cn";
import type { SwitchTarget } from "./types";

type Props = {
  /** Small caption above the current name, e.g. "Workspace". */
  caption: string;
  current: string;
  targets: SwitchTarget[];
  collapsed: boolean;
};

/** Moves between the caller's workspaces and, for account admins, the account console. */
export function ConsoleSwitcher({ caption, current, targets, collapsed }: Props) {
  const groups = [...new Set(targets.map((t) => t.group))];
  return (
    <Menu.Root>
      <Menu.Trigger
        aria-label={`${caption}: ${current}`}
        className={cn(
          "flex h-9 w-full items-center gap-2 rounded-md border border-parchment bg-background px-2 text-left hover:bg-parchment/60",
          collapsed && "justify-center px-0",
        )}
      >
        <Building2 aria-hidden className="size-4 shrink-0 text-ink" />
        {collapsed ? null : (
          <>
            <span className="min-w-0 flex-1">
              <span className="block text-[10px] tracking-wider text-muted uppercase">{caption}</span>
              <span className="block truncate text-xs font-medium text-ink">{current}</span>
            </span>
            <ChevronsUpDown aria-hidden className="size-3.5 text-ink/60" />
          </>
        )}
      </Menu.Trigger>
      <Menu.Portal>
        <Menu.Content side="top" align="start" sideOffset={6} className="z-50 max-h-80 min-w-56 overflow-y-auto rounded-md border border-parchment bg-background p-1 shadow-pop">
          {groups.map((group, index) => (
            <Menu.Group key={group}>
              {index > 0 ? <Menu.Separator className="my-1 h-px bg-parchment" /> : null}
              <Menu.Label className="px-2 py-1 text-[10px] tracking-wider text-muted uppercase">{group}</Menu.Label>
              {targets
                .filter((t) => t.group === group)
                .map((target) => (
                  <Menu.Item key={target.id} asChild>
                    <Link
                      href={target.href}
                      className="flex h-7 cursor-default items-center gap-2 rounded px-2 text-[13px] text-foreground outline-none data-[highlighted]:bg-parchment"
                    >
                      <Check aria-hidden className={cn("size-3.5 text-ochre-deep", !target.current && "invisible")} />
                      <span className="min-w-0 flex-1 truncate">{target.label}</span>
                      {target.hint ? <span className="text-[11px] text-muted">{target.hint}</span> : null}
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

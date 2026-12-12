"use client";

import * as Menu from "@radix-ui/react-dropdown-menu";
import { LogOut, UserRound, Users } from "lucide-react";
import { cn } from "../cn";

type Props = {
  principal: string;
  collapsed: boolean;
  onSignOut: () => void;
  /** Where the account the session signed in to, or the session kind, is named (e.g. "Account acme"). */
  context?: string;
  /** The sign-in page of this console's session kind. */
  signInHref?: string;
};

export function UserMenu({ principal, collapsed, onSignOut, context, signInHref = "/sign-in" }: Props) {
  const signInAgain = () => {
    // A full page load drops every cached query of the old identity.
    window.location.assign(signInHref);
  };
  const item = "flex h-7 cursor-default items-center gap-2 rounded px-2 text-[13px] outline-none data-[highlighted]:bg-subtle";
  return (
    <Menu.Root>
      <Menu.Trigger
        aria-label={`Signed in as ${principal}`}
        className={cn("flex h-8 w-full items-center gap-2 rounded-md px-2 text-left hover:bg-subtle", collapsed && "justify-center px-0")}
      >
        <UserRound aria-hidden className="size-4 shrink-0 text-ink" />
        {collapsed ? null : <span className="truncate text-xs font-medium text-ink">{principal}</span>}
      </Menu.Trigger>
      <Menu.Portal>
        <Menu.Content side="top" align="start" sideOffset={6} className="z-50 min-w-56 rounded-md border border-border bg-surface p-1 shadow-pop">
          <div className="px-2 py-1.5">
            <div className="text-[13px] font-medium text-ink">{principal}</div>
            {context ? <div className="text-[11px] text-muted">{context}</div> : null}
            <div className="text-[11px] text-muted">Development sign-in</div>
          </div>
          <Menu.Separator className="my-1 h-px bg-subtle" />
          {/* A full page load drops every cached query of the old identity. */}
          <Menu.Item onSelect={signInAgain} className={item}>
            <Users aria-hidden className="size-3.5 text-ink" />
            Switch user
          </Menu.Item>
          <Menu.Item onSelect={onSignOut} className={item}>
            <LogOut aria-hidden className="size-3.5 text-ink" />
            Sign out
          </Menu.Item>
        </Menu.Content>
      </Menu.Portal>
    </Menu.Root>
  );
}

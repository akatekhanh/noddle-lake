"use client";

import * as Menu from "@radix-ui/react-dropdown-menu";
import { LogOut, UserRound, Users } from "lucide-react";
import { Fragment } from "react";
import { Avatar } from "../avatar";
import { cn } from "../cn";
import type { MenuAction } from "../menu-button";

type Props = {
  principal: string;
  /** Sidebar variant only: icon-only trigger. */
  collapsed?: boolean;
  onSignOut: () => void;
  /** Where the account the session signed in to, or the session kind, is named (e.g. "Account acme"). */
  context?: string;
  /** The sign-in page of this console's session kind. */
  signInHref?: string;
  /** sidebar: row at the sidebar's foot; topbar: avatar button in the top bar. */
  variant?: "sidebar" | "topbar";
  /** One muted line under the name (e.g. how the session signed in). */
  note?: string;
  /** Extra entries above "Switch user" (e.g. "Command palette"). */
  items?: MenuAction[];
};

const ITEM = "flex h-8 cursor-default items-center gap-2 rounded-md px-2 text-body text-foreground outline-none data-[highlighted]:bg-subtle data-[highlighted]:text-ink";

export function UserMenu({ principal, collapsed = false, onSignOut, context, signInHref = "/sign-in", variant = "sidebar", note, items = [] }: Props) {
  const signInAgain = () => {
    // A full page load drops every cached query of the old identity.
    window.location.assign(signInHref);
  };
  const topbar = variant === "topbar";
  return (
    <Menu.Root>
      <Menu.Trigger
        aria-label={`Signed in as ${principal}`}
        className={cn(
          "flex items-center gap-2 text-left",
          topbar
            ? "h-9 rounded-full p-0.5 transition-colors hover:bg-subtle data-[state=open]:bg-subtle"
            : cn("h-8 w-full rounded-md hover:bg-subtle", collapsed ? "justify-center px-0" : "px-2"),
        )}
      >
        {topbar ? (
          <Avatar name={principal} size="lg" />
        ) : (
          <>
            <UserRound aria-hidden className="size-4 shrink-0 text-ink" />
            {collapsed ? null : <span className="truncate text-xs font-medium text-ink">{principal}</span>}
          </>
        )}
      </Menu.Trigger>
      <Menu.Portal>
        <Menu.Content
          side={topbar ? "bottom" : "top"}
          align={topbar ? "end" : "start"}
          sideOffset={6}
          className="z-50 min-w-64 rounded-lg border border-border bg-surface p-1 shadow-pop motion-safe:animate-pop-in"
        >
          <div className="flex items-center gap-2.5 px-2 py-2.5">
            <Avatar name={principal} size="lg" />
            <div className="min-w-0">
              <div className="truncate text-body font-medium text-ink">{principal}</div>
              {context ? <div className="truncate text-2xs text-muted">{context}</div> : null}
              {note ? <div className="truncate text-2xs text-muted">{note}</div> : null}
            </div>
          </div>
          <Menu.Separator className="-mx-1 my-1 h-px bg-border" />
          {items.map((item) => (
            <Fragment key={item.label}>
              {item.separatorBefore ? <Menu.Separator className="-mx-1 my-1 h-px bg-border" /> : null}
              <Menu.Item onSelect={item.onSelect} disabled={item.disabled} className={ITEM}>
                {item.icon ? <item.icon aria-hidden className="size-3.5 text-muted" /> : null}
                {item.label}
              </Menu.Item>
            </Fragment>
          ))}
          {items.length > 0 ? <Menu.Separator className="-mx-1 my-1 h-px bg-border" /> : null}
          <Menu.Item onSelect={signInAgain} className={ITEM}>
            <Users aria-hidden className="size-3.5 text-muted" />
            Switch user
          </Menu.Item>
          <Menu.Item onSelect={onSignOut} className={ITEM}>
            <LogOut aria-hidden className="size-3.5 text-muted" />
            Sign out
          </Menu.Item>
        </Menu.Content>
      </Menu.Portal>
    </Menu.Root>
  );
}

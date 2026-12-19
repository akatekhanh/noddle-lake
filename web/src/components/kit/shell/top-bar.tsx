"use client";

import { Search } from "lucide-react";
import type { ReactNode } from "react";
import { Kbd } from "../kbd";
import { LakeMark } from "./lake-mark";

type Props = {
  /** Hamburger + drawer (mobile only). */
  mobileNav: ReactNode;
  /** Console or workspace switcher; the console name when there is none. */
  switcher?: ReactNode;
  consoleName: string;
  /** Right end: the user menu. */
  user?: ReactNode;
  onSearch: () => void;
};

/**
 * Slim bar over the page: switcher on the left, the "Jump to" pill in the
 * middle (the command palette), the user menu on the right.
 */
export function TopBar({ mobileNav, switcher, consoleName, user, onSearch }: Props) {
  return (
    <header className="flex h-topbar shrink-0 items-center gap-2 border-b border-border bg-surface px-2 sm:px-4 lg:grid lg:grid-cols-[minmax(0,1fr)_auto_minmax(0,1fr)] lg:gap-4">
      <div className="flex min-w-0 flex-1 items-center gap-1.5">
        {mobileNav}
        <LakeMark className="size-6 md:hidden" />
        <div className="flex min-w-0 flex-1 items-center">
          {switcher ?? <span className="truncate px-1.5 text-body font-medium text-ink">{consoleName}</span>}
        </div>
      </div>
      <button
        type="button"
        onClick={onSearch}
        aria-label="Search and jump to (Command K)"
        aria-keyshortcuts="Meta+K Control+K"
        className="group/jump flex h-8 shrink-0 items-center gap-2 rounded-full border border-transparent bg-subtle px-2.5 text-xs text-muted transition-[background-color,border-color,box-shadow] hover:border-border hover:bg-surface hover:text-foreground hover:shadow-xs max-sm:w-8 max-sm:justify-center max-sm:px-0 sm:w-60 lg:w-[22rem]"
      >
        <Search aria-hidden className="size-3.5 shrink-0 group-hover/jump:text-ink" />
        <span className="hidden flex-1 text-left sm:inline">Jump to...</span>
        <Kbd keys={["Mod", "K"]} className="hidden sm:inline-flex" />
      </button>
      {user ? <div className="flex shrink-0 items-center justify-end">{user}</div> : <div aria-hidden className="hidden lg:block" />}
    </header>
  );
}

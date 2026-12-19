"use client";

import { Search, X } from "lucide-react";
import { useEffect, useRef, type ReactNode } from "react";
import { cn } from "./cn";
import { controlBaseClass } from "./input";
import { Kbd } from "./kbd";

type SearchProps = {
  value: string;
  onChange: (value: string) => void;
  placeholder?: string;
  label?: string;
  /** "/" focuses the box when focus is not in another field (default true). */
  shortcut?: boolean;
};

type Props = {
  /** Optional filter box on the left. Filters replace history (useUrlState). */
  search?: SearchProps;
  /** Quick filters after the search box: FilterChips, a SegmentedControl, Selects. */
  filters?: ReactNode;
  /** Muted note before the actions, e.g. "12 of 40 tables". */
  summary?: ReactNode;
  /** Actions on the right. */
  children?: ReactNode;
  className?: string;
};

function isTypingTarget(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null;
  return !!el && (el.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(el.tagName));
}

export function Toolbar({ search, filters, summary, children, className }: Props) {
  return (
    <div className={cn("flex flex-wrap items-center justify-between gap-2 pb-3", className)}>
      {/* Wants 14rem before it shares the row, so on phones the actions wrap below instead of crushing the search box. */}
      <div className="flex min-w-0 flex-[1_1_14rem] flex-wrap items-center gap-2">
        {search ? <SearchBox {...search} /> : null}
        {filters}
      </div>
      {summary || children ? (
        <div className="flex flex-wrap items-center gap-2">
          {summary ? <span className="num text-xs text-muted">{summary}</span> : null}
          {children}
        </div>
      ) : null}
    </div>
  );
}

function SearchBox({ value, onChange, placeholder, label, shortcut = true }: SearchProps) {
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (!shortcut) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "/" || event.metaKey || event.ctrlKey || event.altKey || isTypingTarget(event.target)) return;
      // Leave "/" alone while a dialog or menu is open over the page.
      if (document.querySelector("[role=dialog],[role=menu]")) return;
      event.preventDefault();
      input.current?.focus();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [shortcut]);

  return (
    <div className="group/search relative w-full sm:w-64">
      <Search aria-hidden className="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-muted transition-colors group-focus-within/search:text-accent" />
      <input
        ref={input}
        type="search"
        aria-label={label ?? placeholder ?? "Filter"}
        placeholder={placeholder ?? "Filter"}
        value={value}
        onChange={(event) => onChange(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "Escape" && value) {
            event.preventDefault();
            onChange("");
          }
        }}
        className={cn(controlBaseClass, "h-7 pr-8 pl-8 text-xs")}
      />
      {value ? (
        <button
          type="button"
          aria-label="Clear filter"
          onClick={() => {
            onChange("");
            input.current?.focus();
          }}
          className="absolute top-1/2 right-1.5 flex size-5 -translate-y-1/2 items-center justify-center rounded text-muted hover:bg-subtle hover:text-ink"
        >
          <X aria-hidden className="size-3" />
        </button>
      ) : shortcut ? (
        <Kbd className="pointer-events-none absolute top-1/2 right-1.5 hidden -translate-y-1/2 sm:inline-flex">/</Kbd>
      ) : null}
    </div>
  );
}

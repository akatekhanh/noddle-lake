"use client";

import { ChevronDown, Check, Loader2 } from "lucide-react";
import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { cn } from "./cn";
import { focusRingClass, setsWidth } from "./input";
import type { SelectOption } from "./select";

type Props = {
  value: string;
  onValueChange: (value: string) => void;
  /** The options loaded so far; the combobox filters them by the typed text (case-insensitive, anywhere in the label). */
  options: SelectOption[];
  "aria-label": string;
  /** Shown when nothing is picked and the list is closed. */
  placeholder?: string;
  size?: "sm" | "md";
  disabled?: boolean;
  className?: string;
  /** More options exist on the server than `options` holds (a paged listing). */
  hasMore?: boolean;
  /** A further page is loading. */
  loadingMore?: boolean;
  /** Loads the next page: from the "Load more" row, when the list is scrolled to its end, and while a search finds too few. */
  onLoadMore?: () => void;
  /** Noun for the list's lines ("catalogs"): "No catalogs match", "Load more catalogs". */
  noun?: string;
};

/** While a search shows fewer matches than this (none named exactly as typed) and more pages exist, the next page loads by itself. */
const ENOUGH_MATCHES = 8;
/** Pages one search may load by itself; past that the "Load more" row stays for the user to ask. */
const AUTO_PAGES = 10;
/** Pixels from the list's end at which scrolling loads the next page. */
const SCROLL_SLACK = 24;

/**
 * A searchable select for long, paged lists (the kit Select lists every
 * option, so it suits only short, fully loaded ones). An editable combobox
 * (WAI-ARIA combobox with a listbox popup): closed it shows the picked
 * label; typing filters the loaded options; arrows, Enter and Escape work
 * as in the Select. With `onLoadMore` it pages: a "Load more" row at the
 * end, scrolling to the end, and a search with few matches load more.
 */
export function Combobox({
  value,
  onValueChange,
  options,
  placeholder,
  size = "md",
  disabled = false,
  className,
  hasMore = false,
  loadingMore = false,
  onLoadMore,
  noun = "options",
  ...aria
}: Props) {
  const id = useId();
  const listId = `${id}-list`;
  const input = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLUListElement>(null);
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const autoLoads = useRef(0);
  // Options count when the last automatic load was asked for: ask again only once that page is in.
  const askedAt = useRef(-1);
  const selected = options.find((o) => o.value === value);
  const needle = query.trim().toLowerCase();
  const shown = needle === "" ? options : options.filter((o) => o.label.toLowerCase().includes(needle));
  const canLoad = hasMore && onLoadMore !== undefined;
  // The "Load more" row is the last option the keyboard reaches.
  const rows = shown.length + (canLoad && !loadingMore ? 1 : 0);
  const loadRow = canLoad && !loadingMore ? shown.length : -1;

  /** Loads the next page unless one is on its way (scrolling and searching ask many times). */
  const requestMore = (): boolean => {
    if (!canLoad || loadingMore || askedAt.current === options.length) return false;
    askedAt.current = options.length;
    onLoadMore();
    return true;
  };

  // A search that finds few of the loaded options (and not the exact name) asks for the next pages,
  // up to AUTO_PAGES per search.
  const exact = shown.some((o) => o.label.toLowerCase() === needle);
  useEffect(() => {
    if (!open || needle === "" || exact || shown.length >= ENOUGH_MATCHES || autoLoads.current >= AUTO_PAGES) return;
    if (requestMore()) autoLoads.current += 1;
  });

  useEffect(() => {
    if (!open) return;
    list.current?.querySelector(`[data-index="${active}"]`)?.scrollIntoView?.({ block: "nearest" });
  }, [active, open]);

  const show = () => {
    if (disabled || open) return;
    setQuery("");
    autoLoads.current = 0;
    setActive(Math.max(0, options.findIndex((o) => o.value === value)));
    setOpen(true);
  };
  const close = () => {
    setOpen(false);
    setQuery("");
  };
  const pick = (index: number) => {
    if (index === loadRow) {
      // Asked for by the user: always, even right after a failed page.
      askedAt.current = options.length;
      onLoadMore?.();
      return;
    }
    const option = shown[index];
    if (!option || option.disabled) return;
    onValueChange(option.value);
    close();
  };
  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      if (!open) return show();
      const step = event.key === "ArrowDown" ? 1 : -1;
      setActive((i) => Math.min(Math.max(i + step, 0), Math.max(rows - 1, 0)));
    } else if (event.key === "Enter" && open) {
      event.preventDefault();
      pick(active);
    } else if (event.key === "Escape" && open) {
      event.preventDefault();
      event.stopPropagation();
      close();
    } else if (event.key === "Tab" && open) {
      close();
    }
  };
  const onScroll = () => {
    const el = list.current;
    if (el && el.scrollTop + el.clientHeight >= el.scrollHeight - SCROLL_SLACK) requestMore();
  };
  const optionId = (index: number) => `${id}-option-${index}`;
  const rowClass = (index: number) =>
    cn(
      "relative flex cursor-default items-center rounded-md pr-2 pl-7 text-foreground select-none",
      size === "sm" ? "h-7 text-xs" : "h-8 text-body",
      index === active && "bg-subtle text-ink",
    );

  return (
    <div
      className={cn("relative", !setsWidth(className) && "w-full", className)}
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget as Node | null)) close();
      }}
    >
      <input
        ref={input}
        role="combobox"
        aria-label={aria["aria-label"]}
        aria-expanded={open}
        aria-controls={listId}
        aria-autocomplete="list"
        aria-activedescendant={open && rows > 0 ? optionId(Math.min(active, rows - 1)) : undefined}
        autoComplete="off"
        spellCheck={false}
        disabled={disabled}
        value={open ? query : (selected?.label ?? "")}
        placeholder={open ? (selected?.label ?? `Search ${noun}`) : placeholder}
        onChange={(event) => {
          if (!open) show();
          setQuery(event.target.value);
          autoLoads.current = 0;
          setActive(0);
        }}
        onClick={show}
        onKeyDown={onKeyDown}
        className={cn(
          "w-full truncate rounded-md border border-border bg-surface pr-7 pl-2.5 text-foreground shadow-xs transition-[border-color,box-shadow]",
          "placeholder:text-muted hover:border-muted/40 disabled:cursor-not-allowed disabled:opacity-60",
          open && "placeholder:text-foreground",
          focusRingClass,
          size === "sm" ? "h-7 text-xs" : "h-control text-body",
        )}
      />
      <ChevronDown aria-hidden className="pointer-events-none absolute top-1/2 right-2 size-3.5 -translate-y-1/2 text-muted" />
      {open ? (
        <ul
          ref={list}
          id={listId}
          role="listbox"
          aria-label={aria["aria-label"]}
          onScroll={onScroll}
          // Keep the focus in the input while the list is clicked.
          onMouseDown={(event) => event.preventDefault()}
          className="absolute top-full left-0 z-50 mt-1 max-h-72 w-full min-w-48 overflow-y-auto rounded-lg border border-border bg-surface p-1 shadow-pop motion-safe:animate-pop-in"
        >
          {shown.map((option, index) => (
            <li
              key={option.value}
              id={optionId(index)}
              data-index={index}
              role="option"
              aria-selected={option.value === value}
              aria-disabled={option.disabled || undefined}
              onMouseEnter={() => setActive(index)}
              onClick={() => pick(index)}
              className={cn(rowClass(index), option.disabled && "opacity-50", option.value === value && "font-medium")}
            >
              {option.value === value ? <Check aria-hidden className="absolute left-2 size-3.5 text-accent" /> : null}
              <span className="truncate">{option.label}</span>
              {option.hint ? <span className="ml-auto pl-3 text-2xs text-muted">{option.hint}</span> : null}
            </li>
          ))}
          {loadRow >= 0 ? (
            <li
              id={optionId(loadRow)}
              data-index={loadRow}
              role="option"
              aria-selected={false}
              onMouseEnter={() => setActive(loadRow)}
              onClick={() => pick(loadRow)}
              className={cn(rowClass(loadRow), "text-accent")}
            >
              Load more {noun}
            </li>
          ) : null}
          {loadingMore ? (
            <li role="presentation" className={cn(rowClass(-1), "text-muted")}>
              <Loader2 aria-hidden className="absolute left-2 size-3.5 animate-spin" />
              Loading more {noun}...
            </li>
          ) : null}
          {shown.length === 0 && !loadingMore ? (
            <li role="presentation" className={cn(rowClass(-1), "text-muted")}>
              {canLoad ? `No loaded ${noun} match` : `No ${noun} match`}
            </li>
          ) : null}
        </ul>
      ) : null}
    </div>
  );
}

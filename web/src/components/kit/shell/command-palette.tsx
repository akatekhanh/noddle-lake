"use client";

import * as RadixDialog from "@radix-ui/react-dialog";
import { Clock, CornerDownLeft, Loader2, Search, type LucideIcon } from "lucide-react";
import { useRouter } from "next/navigation";
import { createContext, useContext, useId, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { cn } from "../cn";
import { renderIcon, type IconLike } from "../icon-tile";
import { Kbd } from "../kbd";
import { useCommandSearch } from "./command-search";
import type { RecentItem } from "./recent-items";

/** One entry of the command palette: a place to go or an action to run. */
export type CommandItem = {
  id: string;
  label: string;
  /** Section heading, e.g. "Go to", "Switch to", "Actions". */
  group: string;
  href?: string;
  onSelect?: () => void;
  /** A lucide icon, or an element such as `<ObjectIcon kind="table" />` (search results). */
  icon?: IconLike;
  /** Muted note at the right ("admin", "Table"). */
  hint?: string;
  /** Extra words the filter matches (area description, synonyms). */
  keywords?: string;
  shortcut?: string[];
};

type PaletteApi = { open: () => void };

export const CommandPaletteContext = createContext<PaletteApi>({ open: () => undefined });

/** Opens the console's command palette (e.g. from an empty state's "Jump to..." link). */
export function useCommandPalette(): PaletteApi {
  return useContext(CommandPaletteContext);
}

function matches(item: CommandItem, words: string[]): boolean {
  const text = `${item.label} ${item.group} ${item.hint ?? ""} ${item.keywords ?? ""}`.toLowerCase();
  return words.every((word) => text.includes(word));
}

type Props = {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  items: CommandItem[];
  recent: RecentItem[];
  /** Icon of a recent item's area. */
  areaIcon?: (area: string | undefined) => LucideIcon | undefined;
};

/** Cmd/Ctrl+K palette over the console's areas, recent items, switch targets and actions. */
export function CommandPalette({ open, onOpenChange, items, recent, areaIcon }: Props) {
  return (
    <RadixDialog.Root open={open} onOpenChange={onOpenChange}>
      <RadixDialog.Portal>
        <RadixDialog.Overlay className="fixed inset-0 z-[55] bg-ink/30 motion-safe:animate-fade-in" />
        <RadixDialog.Content
          aria-describedby={undefined}
          className="fixed top-[12dvh] left-1/2 z-[56] flex max-h-[70dvh] w-[calc(100vw-2rem)] max-w-xl -translate-x-1/2 flex-col overflow-hidden rounded-xl border border-border bg-surface shadow-panel focus:outline-none"
        >
          <RadixDialog.Title className="sr-only">Command palette</RadixDialog.Title>
          {open ? <PaletteBody items={items} recent={recent} areaIcon={areaIcon} onDone={() => onOpenChange(false)} /> : null}
        </RadixDialog.Content>
      </RadixDialog.Portal>
    </RadixDialog.Root>
  );
}

function PaletteBody({ items, recent, areaIcon, onDone }: Omit<Props, "open" | "onOpenChange"> & { onDone: () => void }) {
  const router = useRouter();
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const listId = useId();
  const list = useRef<HTMLDivElement>(null);

  const all = useMemo<CommandItem[]>(
    () => [
      ...recent.map((r) => ({ id: `recent:${r.href}`, label: r.label, group: "Recent", href: r.href, hint: r.kind, icon: areaIcon?.(r.area) ?? Clock })),
      ...items,
    ],
    [recent, items, areaIcon],
  );
  const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const remote = useCommandSearch(query);
  // The source's items are its own answer to the query: not filtered again.
  const shown = [...all.filter((item) => matches(item, words)).slice(0, 60), ...remote.items];
  const groups = [...new Set(shown.map((i) => i.group))];
  const ordered = groups.flatMap((g) => shown.filter((i) => i.group === g));
  const current = Math.min(active, Math.max(0, ordered.length - 1));

  const run = (item: CommandItem) => {
    onDone();
    if (item.onSelect) item.onSelect();
    else if (item.href) {
      if (/^https?:\/\//.test(item.href)) window.location.assign(item.href);
      else router.push(item.href);
    }
  };

  const move = (step: number) => {
    if (ordered.length === 0) return;
    const next = (current + step + ordered.length) % ordered.length;
    setActive(next);
    list.current?.querySelector(`[data-index="${next}"]`)?.scrollIntoView({ block: "nearest" });
  };

  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key === "ArrowDown") move(1);
    else if (event.key === "ArrowUp") move(-1);
    else if (event.key === "Home") setActive(0);
    else if (event.key === "End") setActive(ordered.length - 1);
    else if (event.key === "Enter" && ordered[current]) run(ordered[current]);
    else return;
    event.preventDefault();
  };

  const optionId = (index: number) => `${listId}-o${index}`;
  return (
    <>
      <div className="flex h-12 shrink-0 items-center gap-2.5 border-b border-border px-4">
        <Search aria-hidden className="size-4 shrink-0 text-muted" />
        <input
          autoFocus
          role="combobox"
          aria-expanded="true"
          aria-controls={listId}
          aria-activedescendant={ordered.length ? optionId(current) : undefined}
          aria-autocomplete="list"
          aria-label={remote.group ? "Search objects, pages and actions" : "Search pages and actions"}
          placeholder={remote.group ? "Search objects, or jump to an area or an action" : "Jump to an area, a recent item or an action"}
          value={query}
          onChange={(event) => {
            setQuery(event.target.value);
            setActive(0);
          }}
          onKeyDown={onKeyDown}
          className="h-full min-w-0 flex-1 bg-transparent text-body text-ink placeholder:text-muted focus:outline-none"
        />
        <Kbd>Esc</Kbd>
      </div>
      <div ref={list} id={listId} role="listbox" aria-label="Results" className="min-h-0 flex-1 overflow-y-auto p-1.5">
        {ordered.length === 0 && !remote.loading ? <p className="px-3 py-6 text-center text-xs text-muted">Nothing matches &quot;{query}&quot;.</p> : null}
        {groups.map((group) => (
          <div key={group} role="group" aria-label={group} className="pb-1">
            <div aria-hidden className="caps px-2 pt-1.5 pb-1">
              {group}
            </div>
            {ordered.map((item, index) => {
              if (item.group !== group) return null;
              const selected = index === current;
              return (
                <div
                  key={item.id}
                  id={optionId(index)}
                  data-index={index}
                  role="option"
                  aria-selected={selected}
                  onMouseMove={() => setActive(index)}
                  onClick={() => run(item)}
                  className={cn("flex h-9 cursor-pointer items-center gap-2.5 rounded-lg px-2 text-body", selected ? "bg-accent-soft text-ink" : "text-foreground")}
                >
                  <span
                    aria-hidden
                    className={cn("flex size-6 shrink-0 items-center justify-center rounded-md", selected ? "bg-surface text-accent shadow-segment" : "bg-subtle text-muted")}
                  >
                    {renderIcon(item.icon, "size-3.5")}
                  </span>
                  <span className="min-w-0 flex-1 truncate">{item.label}</span>
                  {item.hint ? <span className="shrink-0 text-2xs text-muted">{item.hint}</span> : null}
                  {item.shortcut ? <Kbd keys={item.shortcut} /> : null}
                  {selected ? <CornerDownLeft aria-hidden className="size-3.5 shrink-0 text-muted" /> : null}
                </div>
              );
            })}
          </div>
        ))}
        {remote.group && (remote.loading || remote.failed) && remote.items.length === 0 ? (
          <p role="status" className="flex items-center gap-2 px-2 py-2 text-xs text-muted">
            {remote.loading ? <Loader2 aria-hidden className="size-3.5 motion-safe:animate-spin" /> : null}
            {remote.loading ? `Searching ${remote.group.toLowerCase()}...` : `${remote.group} search is not available right now.`}
          </p>
        ) : null}
      </div>
      <div className="flex h-9 shrink-0 items-center gap-3 border-t border-border bg-background px-4 text-2xs text-muted">
        <span className="flex items-center gap-1">
          <Kbd keys={["↑"]} />
          <Kbd keys={["↓"]} /> to move
        </span>
        <span className="flex items-center gap-1">
          <Kbd keys={["Enter"]} /> to open
        </span>
      </div>
    </>
  );
}

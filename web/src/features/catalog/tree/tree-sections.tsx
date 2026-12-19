"use client";

import { ChevronRight, SearchX } from "lucide-react";
import { Button, cn } from "@/components/kit";

// Root-level pieces of the tree: collapsible section headings (Pinned,
// Recent, Lakehouse, Databases, Foreign, System) and the filter's empty
// state. Headings are not tree items: arrow keys move over the nodes only.

type HeadingProps = {
  label: string;
  count?: number;
  /** Collapsible headings get a chevron and a button; plain ones are a label. */
  collapsed?: boolean;
  onToggle?: () => void;
  action?: { label: string; onClick: () => void };
};

export function SectionHeading({ label, count, collapsed, onToggle, action }: HeadingProps) {
  const inner = (
    <>
      {onToggle ? (
        <ChevronRight aria-hidden className={cn("size-3 shrink-0 transition-transform motion-reduce:transition-none", !collapsed && "rotate-90")} />
      ) : null}
      <span>{label}</span>
      {count !== undefined ? <span className="num rounded bg-subtle px-1 text-2xs leading-4 font-medium tracking-normal text-muted">{count}</span> : null}
    </>
  );
  return (
    <li role="none" className="group/heading mt-3 flex h-6 items-center justify-between gap-2 pr-1 pl-1 first:mt-0">
      {onToggle ? (
        <button
          type="button"
          aria-expanded={!collapsed}
          onClick={onToggle}
          className="caps flex min-w-0 items-center gap-1 rounded px-1 py-0.5 hover:text-ink focus-visible:outline-2"
        >
          {inner}
        </button>
      ) : (
        <span className="caps flex items-center gap-1 px-1">{inner}</span>
      )}
      {action ? (
        <button
          type="button"
          onClick={action.onClick}
          className="rounded px-1 text-2xs font-medium text-muted opacity-0 group-hover/heading:opacity-100 hover:text-ink focus-visible:opacity-100"
        >
          {action.label}
        </button>
      ) : null}
    </li>
  );
}

/** The filter matched nothing loaded (and nothing was found on the server). */
export function FilterEmpty({ filter, onClear }: { filter: string; onClear: () => void }) {
  return (
    <li role="none" className="mx-1 mt-2 flex flex-col items-center gap-1.5 rounded-lg border border-dashed border-border px-3 py-6 text-center">
      <SearchX aria-hidden className="size-5 text-muted" />
      <p className="text-body font-medium text-ink">No matches</p>
      <p className="text-xs text-muted">
        Nothing loaded so far is named like &quot;{filter}&quot;. Open a catalog to search inside it, or type catalog.schema.table.
      </p>
      <Button size="xs" variant="ghost" onClick={onClear}>
        Clear filter
      </Button>
    </li>
  );
}

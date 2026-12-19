import type { ReactNode } from "react";
import { cn } from "./cn";
import { CopyButton } from "./copy-button";

export type KeyValue = {
  label: string;
  value: ReactNode;
  /** Monospace value (ids, paths, FQNs). */
  mono?: boolean;
  /** Text to copy; shows a copy button after the value. */
  copy?: string;
  /** Hide the row when true (e.g. an optional field that is unset). */
  hidden?: boolean;
};

type ListProps = {
  items: KeyValue[];
  /** Label column beside the value (default) or the label above it. */
  layout?: "side" | "stacked";
  /** Grid columns of stacked items on wide screens. */
  columns?: 1 | 2 | 3;
  className?: string;
};

const EMPTY = <span className="text-muted">-</span>;

/** Details as a semantic <dl>: overview panels, slide-over summaries. */
export function KeyValueList({ items, layout = "side", columns = 1, className }: ListProps) {
  const shown = items.filter((item) => !item.hidden);
  if (layout === "stacked") {
    return (
      <dl className={cn("grid gap-x-6 gap-y-3", columns === 2 && "sm:grid-cols-2", columns === 3 && "sm:grid-cols-2 lg:grid-cols-3", className)}>
        {shown.map((item) => (
          <div key={item.label} className="min-w-0">
            <dt className="caps">{item.label}</dt>
            <dd className="mt-0.5">
              <Value item={item} />
            </dd>
          </div>
        ))}
      </dl>
    );
  }
  return (
    <dl className={cn("grid grid-cols-[minmax(7rem,max-content)_1fr] gap-x-4 text-body", className)}>
      {shown.map((item) => (
        <div key={item.label} className="col-span-2 grid grid-cols-subgrid border-b border-border py-1.5 last:border-b-0">
          <dt className="text-xs leading-5 text-muted">{item.label}</dt>
          <dd className="min-w-0">
            <Value item={item} />
          </dd>
        </div>
      ))}
    </dl>
  );
}

function Value({ item }: { item: KeyValue }) {
  const empty = item.value === null || item.value === undefined || item.value === "";
  return (
    <span className="flex min-w-0 items-center gap-0.5">
      <span className={cn("min-w-0 break-words text-foreground", item.mono && "ident break-all")}>{empty ? EMPTY : item.value}</span>
      {item.copy ? <CopyButton value={item.copy} label={`Copy ${item.label.toLowerCase()}`} /> : null}
    </span>
  );
}

type StripProps = { items: KeyValue[]; className?: string };

/** One line of key facts under a page or panel title: "Owner ann · Mode saas · Created 3 d ago". */
export function FactsStrip({ items, className }: StripProps) {
  const shown = items.filter((item) => !item.hidden);
  if (shown.length === 0) return null;
  return (
    <dl className={cn("flex flex-wrap items-center gap-x-4 gap-y-1 text-xs", className)}>
      {shown.map((item) => (
        <div key={item.label} className="flex min-w-0 items-center gap-1.5">
          <dt className="text-muted">{item.label}</dt>
          <dd className={cn("flex min-w-0 items-center gap-0.5 font-medium text-foreground", item.mono && "ident font-normal")}>
            {item.value === null || item.value === undefined || item.value === "" ? EMPTY : item.value}
            {item.copy ? <CopyButton value={item.copy} label={`Copy ${item.label.toLowerCase()}`} /> : null}
          </dd>
        </div>
      ))}
    </dl>
  );
}

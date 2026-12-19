import Link from "next/link";
import { cn } from "./cn";
import { normalizeStatus, STATUS, type CanonicalStatus } from "./status";

export type StripItem = {
  /** Any raw backend state; mapped through the canonical vocabulary. */
  status: string | null | undefined;
  /** Hover text, e.g. "Run 412 - failed - 3 min ago". */
  label?: string;
  href?: string;
};

// Shape and fill tell the states apart (not colour alone): full solid bars
// for finished runs, a destructive bar for failures, an ember live bar for
// running work, short outlined bars for anything not run yet.
const BAR: Record<CanonicalStatus, string> = {
  succeeded: "h-4 bg-ink/80",
  ready: "h-4 bg-ink/80",
  failed: "h-4 bg-destructive",
  running: "h-4 bg-ember motion-safe:animate-shimmer",
  provisioning: "h-4 bg-ember motion-safe:animate-shimmer",
  pending: "h-2.5 border border-muted bg-surface",
  cancelled: "h-2.5 bg-muted/50",
  unknown: "h-2.5 border border-dashed border-muted bg-surface",
};

type Props = {
  /** Oldest first; render the last N (default 10) as slots. */
  items: StripItem[];
  /** Slots shown; missing history renders empty slots so strips align in a column. */
  slots?: number;
  /** What the items are, for the summary label ("runs"). */
  noun?: string;
  className?: string;
};

/** Last-N run statuses as a row of small bars, e.g. in a jobs table. */
export function MiniStatusStrip({ items, slots = 10, noun = "runs", className }: Props) {
  const shown = items.slice(-slots);
  const counts = new Map<CanonicalStatus, number>();
  for (const item of shown) {
    const status = normalizeStatus(item.status);
    counts.set(status, (counts.get(status) ?? 0) + 1);
  }
  const summary =
    shown.length === 0
      ? `No ${noun} yet`
      : `Last ${shown.length} ${noun}: ${[...counts].map(([status, n]) => `${n} ${STATUS[status].label.toLowerCase()}`).join(", ")}`;
  const empty = Math.max(0, slots - shown.length);
  return (
    <span role="img" aria-label={summary} title={summary} className={cn("inline-flex h-4 items-end gap-0.5", className)}>
      {Array.from({ length: empty }, (_, i) => (
        <span key={`e${i}`} aria-hidden className="h-1 w-1.5 rounded-sm bg-subtle" />
      ))}
      {shown.map((item, i) => {
        const status = normalizeStatus(item.status);
        const bar = <span aria-hidden className={cn("block w-1.5 rounded-sm", BAR[status])} />;
        const title = item.label ?? STATUS[status].label;
        return item.href ? (
          <Link key={i} href={item.href} title={title} tabIndex={-1} className="flex items-end">
            {bar}
          </Link>
        ) : (
          <span key={i} title={title} className="flex items-end">
            {bar}
          </span>
        );
      })}
    </span>
  );
}

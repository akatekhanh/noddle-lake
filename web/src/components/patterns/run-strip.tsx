"use client";

import { MiniStatusStrip } from "@/components/kit";
import { formatAbsolute } from "@/lib/format";

export type StripRun = { id: string; status: string; at?: number | null; href?: string };

type Props = {
  /** Newest first, as the APIs return them; undefined while loading. */
  runs: StripRun[] | undefined;
  slots?: number;
  noun?: string;
};

/** The last N runs as the kit's mini status strip (oldest left), from a newest-first list. */
export function RunStrip({ runs, slots = 10, noun = "runs" }: Props) {
  if (!runs) return <span aria-hidden className="inline-flex h-4 w-[70px] animate-pulse rounded bg-subtle" />;
  const items = runs
    .slice(0, slots)
    .reverse()
    .map((run) => ({ status: run.status, href: run.href, label: `${run.id.slice(0, 8)} - ${run.status}${run.at ? ` - ${formatAbsolute(run.at)}` : ""}` }));
  return <MiniStatusStrip items={items} slots={slots} noun={noun} />;
}

"use client";

import { Copy, Info } from "lucide-react";
import { Button, EmptyState, Skeleton, useToast } from "@/components/kit";
import { formatCount, formatDuration } from "@/lib/format";
import type { QueryResult } from "@/lib/gateway/run-query";
import { toTsv } from "./cells";
import { QueryError } from "./query-error";
import { ResultsGrid } from "./results-grid";

export type ExecutedQuery = { sql: string; elapsedMs: number; result: QueryResult };

type Props = { running: boolean; error: unknown; executed: ExecutedQuery | null };

/** Status line, truncation banner, copy as TSV and the grid of the last run. */
export function ResultsPanel({ running, error, executed }: Props) {
  const { toast } = useToast();
  if (running) {
    return (
      <div aria-busy className="flex flex-col gap-2">
        <Skeleton className="h-4 w-40" />
        <Skeleton className="h-32 w-full" />
      </div>
    );
  }
  if (error) return <QueryError error={error} />;
  if (!executed) {
    return <EmptyState kind="no-data" compact title="No results yet" description="Pick a mart on the left or write a SELECT, then run it." />;
  }
  const { result } = executed;

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(toTsv(result.columns, result.rows));
      toast({ title: `Copied ${formatCount(result.rows.length)} rows as TSV.` });
    } catch {
      toast({ title: "Could not copy", description: "The browser refused clipboard access.", tone: "error" });
    }
  };

  return (
    <div className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-muted">
        <span className="tabular-nums" role="status">
          {formatCount(result.row_count)} {result.row_count === 1 ? "row" : "rows"} in {formatDuration(executed.elapsedMs)}
        </span>
        <Button size="sm" icon={Copy} onClick={() => void copy()} disabled={result.rows.length === 0}>
          Copy as TSV
        </Button>
      </div>
      {result.truncated ? (
        <p role="note" className="flex items-start gap-1.5 rounded-md border border-ochre/50 bg-ochre/10 px-3 py-1.5 text-xs text-ink">
          <Info aria-hidden className="mt-0.5 size-3.5 shrink-0 text-ochre-deep" />
          Truncated: the gateway returned the first {formatCount(result.rows.length)} rows. Copy covers these rows only; add a LIMIT or a filter to
          see the rest.
        </p>
      ) : null}
      {result.columns.length === 0 ? <p className="text-xs text-muted">The query returned no columns.</p> : <ResultsGrid result={result} />}
    </div>
  );
}

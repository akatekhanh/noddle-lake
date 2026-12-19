"use client";

import { Ban } from "lucide-react";
import { useState } from "react";
import { EmptyState, ErrorBanner, Skeleton, useToast } from "@/components/kit";
import { useNow } from "@/features/insights/format";
import type { Compute } from "@/lib/api/endpoints/compute";
import { formatDuration } from "@/lib/format";
import { isApiError } from "@/lib/api/errors";
import type { QueryResult } from "@/lib/gateway/run-query";
import type { TabRun } from "../run/use-statement-runs";
import { copyValue, selectionLabel, selectionText, type GridSelection } from "./grid-selection";
import { QueryError } from "./query-error";
import { RefusedStatement } from "./refused-statement";
import { ResultSummary } from "./result-summary";
import { ResultsGrid } from "./results-grid";
import { SelectionBar } from "./selection-bar";
import { ValuePanel } from "./value-panel";

type Props = {
  run: TabRun | undefined;
  warehouse: Compute | undefined;
  /** "Fix with assistant" on a failed statement: its SQL and error (the SQL assistant). */
  onFix?: (sql: string, error: string) => void;
};

/** What a running statement is doing, in words. */
function runningLabel(run: TabRun, warehouse: Compute | undefined): string {
  if (run.cancelling) return "Cancelling";
  if (run.kind === "marts") return "Running";
  if (!run.statement) return "Submitting";
  if (run.statement.status === "pending") {
    return warehouse && (warehouse.state === "starting" || warehouse.state === "stopped")
      ? `Waiting for warehouse ${warehouse.name} to start`
      : "Queued on the warehouse";
  }
  return "Running";
}

function Running({ run, warehouse }: { run: TabRun; warehouse: Compute | undefined }) {
  const now = useNow(true, 1000);
  return (
    <div aria-busy className="flex flex-col gap-2">
      <p role="status" className="text-xs text-muted tabular-nums">
        {runningLabel(run, warehouse)} - {formatDuration(Math.max(0, now - run.startedAt))}
      </p>
      {run.error ? <ErrorBanner error={run.error} /> : null}
      <Skeleton className="h-32 w-full" />
    </div>
  );
}

function Succeeded({ run, result }: { run: TabRun; result: QueryResult }) {
  const { toast } = useToast();
  const [selection, setSelection] = useState<GridSelection>(null);
  const [opened, setOpened] = useState<{ row: number; col: number } | null>(null);

  const copyText = async (text: string, what: string) => {
    try {
      await navigator.clipboard.writeText(text);
      toast({ title: `Copied ${what}.` });
    } catch {
      toast({ title: "Could not copy", description: "The browser refused clipboard access.", tone: "error" });
    }
  };
  const copySelection = () => void copyText(selectionText(selection, result), selectionLabel(selection, result).replace(/^./, (c) => c.toLowerCase()));
  const open = (row: number, col: number) => setOpened({ row, col });

  return (
    <div className="flex flex-col gap-2">
      <ResultSummary result={result} durationMs={run.durationMs ?? run.elapsedMs} bytesRead={run.bytesRead} />
      {result.columns.length === 0 ? (
        <p className="text-xs text-muted">The statement returned no columns.</p>
      ) : (
        <>
          <ResultsGrid result={result} selection={selection} onSelect={setSelection} onCopy={copySelection} onOpen={open} />
          {result.rows.length === 0 ? (
            <p className="text-xs text-muted">No rows matched. The columns above are what the statement returns.</p>
          ) : (
            <SelectionBar result={result} selection={selection} onCopy={copySelection} onOpen={open} onClear={() => setSelection(null)} />
          )}
        </>
      )}
      <ValuePanel
        open={opened !== null}
        onOpenChange={(value) => (value ? undefined : setOpened(null))}
        column={opened ? result.columns[opened.col] : undefined}
        row={opened?.row ?? 0}
        value={opened ? result.rows[opened.row]?.[opened.col] : undefined}
        onCopy={() => opened && void copyText(copyValue(result.rows[opened.row]?.[opened.col]), "value")}
      />
    </div>
  );
}

/** Status line, cancel state, errors, truncation notice, export, the grid and its selection of a tab's last run. */
export function ResultsPanel({ run, warehouse, onFix }: Props) {
  if (!run) {
    return (
      <EmptyState
        kind="no-data"
        compact
        title="No results yet"
        description="Insert a table from the catalog on the left, or write a statement, then run it."
      />
    );
  }
  if (run.phase === "running") return <Running run={run} warehouse={warehouse} />;
  if (run.phase === "failed") {
    // A refusal is an access cue (which table, which privilege, whom to ask), not an error dump.
    if (isApiError(run.error) && run.error.code === "PERMISSION_DENIED") return <RefusedStatement key={run.startedAt} run={run} error={run.error} />;
    return <QueryError error={run.error} onFix={onFix ? (error) => onFix(run.sql, error) : undefined} />;
  }
  if (run.phase === "cancelled") {
    return (
      <p role="status" className="flex items-center gap-1.5 text-xs text-muted">
        <Ban aria-hidden className="size-3.5 text-ink/60" />
        Cancelled after {formatDuration(run.elapsedMs)}. No rows were returned.
      </p>
    );
  }
  // Keyed by the run, so a new result starts with no selection.
  return run.result ? <Succeeded key={run.startedAt} run={run} result={run.result} /> : null;
}

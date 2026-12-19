"use client";

import { Grid3x3 } from "lucide-react";
import { Card, cn, DataTable, EmptyState, Select, type Column } from "@/components/kit";
import { formatCount } from "@/lib/format";
import { useUrlState } from "@/lib/url-state";
import { bestRate, comparisonMatrix, formatRate, type MatrixCell } from "./matrix";
import { useDatasets, useRuns } from "./queries";

/** Most run columns shown (the table keeps six physical columns at most). */
export const MAX_COMPARED = 5;

type Row = { scorer: string; cells: Record<string, MatrixCell>; /** Best rate among the shown runs. */ best: number | null };

export function MatrixCellView({ cell, best }: { cell: MatrixCell | undefined; best: boolean }) {
  if (!cell) return <span className="text-xs text-muted">not scored</span>;
  const judged = cell.passed + cell.failed;
  return (
    <span className="flex flex-col items-end">
      <span className={cn("tabular-nums", best ? "font-semibold text-ink" : "text-foreground")}>{formatRate(cell.rate)}</span>
      <span className="text-[11px] text-muted tabular-nums">
        {formatCount(cell.passed)}/{formatCount(judged)}
        {cell.skipped > 0 ? `, ${formatCount(cell.skipped)} skipped` : ""}
      </span>
    </span>
  );
}

/**
 * The comparison matrix of one dataset (?compare_dataset=): a row per
 * scorer, a column per succeeded run (label, else candidate and date), each
 * cell the pass rate passed/(passed+failed) with its counts; skipped rows
 * are shown apart and never count. The best rate of a row is bold.
 */
export function CompareTab() {
  const { get, patch } = useUrlState();
  const datasets = useDatasets();
  const datasetId = get("compare_dataset") ?? datasets.data?.[0]?.id ?? "";
  const runs = useRuns(datasetId);
  const matrix = comparisonMatrix(datasetId ? (runs.data ?? []) : []);
  const shown = matrix.columns.slice(-MAX_COMPARED);
  const hidden = matrix.columns.length - shown.length;
  const rows: Row[] = matrix.scorers.map((scorer) => {
    const cells = matrix.cells[scorer] ?? {};
    const visible = Object.fromEntries(shown.flatMap((c) => (cells[c.run.id] ? [[c.run.id, cells[c.run.id]!]] : [])));
    return { scorer, cells, best: bestRate(visible) };
  });

  const columns: Column<Row>[] = [
    { id: "scorer", header: "Scorer", cell: (r) => <span className="font-mono text-xs break-all text-ink">{r.scorer}</span> },
    ...shown.map(
      (col, i): Column<Row> => ({
        id: col.run.id,
        header: col.label,
        headerHint: col.detail,
        numeric: true,
        flex: i === shown.length - 1,
        cell: (r) => {
          const cell = r.cells[col.run.id];
          return <MatrixCellView cell={cell} best={r.best !== null && cell?.rate === r.best} />;
        },
      }),
    ),
  ];

  return (
    <Card
      flush
      title="Comparison"
      icon={Grid3x3}
      description={
        hidden > 0
          ? `The ${MAX_COMPARED} newest succeeded runs; ${hidden} older not shown.`
          : matrix.pending > 0
            ? `${matrix.pending} run${matrix.pending === 1 ? "" : "s"} not finished yet or without counts.`
            : "Pass rate per scorer: passed over judged rows. Skipped rows had nothing to judge."
      }
      actions={
        <Select
          size="sm"
          aria-label="Dataset compared"
          className="w-56"
          value={datasetId}
          placeholder="Pick a dataset"
          onValueChange={(value) => patch({ compare_dataset: value }, "replace")}
          options={(datasets.data ?? []).map((d) => ({ value: d.id, label: d.table }))}
        />
      }
    >
      <DataTable
        aria-label="Comparison matrix"
        columns={columns}
        rows={datasetId ? (runs.data ? rows : undefined) : []}
        rowKey={(r) => r.scorer}
        error={runs.error ?? datasets.error}
        onRetry={() => void runs.refetch()}
        empty={
          <EmptyState
            kind="no-data"
            compact
            title={datasetId ? "No succeeded runs on this dataset" : "No dataset"}
            description={datasetId ? "Run two endpoints or two agent versions on it to compare them per scorer." : "Create a dataset first."}
          />
        }
      />
    </Card>
  );
}

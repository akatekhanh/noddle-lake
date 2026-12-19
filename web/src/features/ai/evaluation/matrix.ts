import type { EvaluationRun } from "@/lib/api/endpoints/ai-agents";
import { formatTimestamp } from "@/lib/format";

// The comparison matrix of one dataset (business-spec ai.evaluation): rows
// are scorers, columns are runs, and each cell is the pass rate
// passed / (passed + failed) with its counts; skipped rows are counted
// apart and never lower the rate.

export type MatrixCell = { passed: number; failed: number; skipped: number; /** null: nothing was judged. */ rate: number | null };

export type MatrixColumn = { run: EvaluationRun; label: string; detail: string };

export type Matrix = {
  columns: MatrixColumn[];
  /** Scorer names in the order they first appear (newest run first). */
  scorers: string[];
  /** cells[scorer][runId], absent when the run had no such scorer. */
  cells: Record<string, Record<string, MatrixCell>>;
  /** Runs left out: not succeeded yet, or without results. */
  pending: number;
};

export function passRate(passed: number, failed: number): number | null {
  const judged = passed + failed;
  return judged > 0 ? passed / judged : null;
}

/** "82%" or "-" (nothing judged). */
export function formatRate(rate: number | null): string {
  return rate === null ? "-" : `${Math.round(rate * 1000) / 10}%`;
}

/** The run's label, else its candidate endpoint; the detail line names the candidate entity and the date. */
export function runColumnLabel(run: EvaluationRun): { label: string; detail: string } {
  const label = run.label?.trim() || run.candidate_endpoint;
  const detail = [run.label?.trim() ? run.candidate_endpoint : null, run.candidate_entity ?? null, formatTimestamp(run.created_at)].filter(Boolean).join(" - ");
  return { label, detail };
}

/** Builds the matrix from the runs of one dataset (any order; columns oldest first, so the newest is rightmost). */
export function comparisonMatrix(runs: readonly EvaluationRun[]): Matrix {
  const done = runs.filter((r) => r.state === "succeeded" && (r.results ?? []).length > 0);
  const columns = [...done].sort((a, b) => a.created_at - b.created_at).map((run) => ({ run, ...runColumnLabel(run) }));
  const scorers: string[] = [];
  const cells: Matrix["cells"] = {};
  for (const run of [...done].sort((a, b) => b.created_at - a.created_at)) {
    for (const r of run.results ?? []) {
      if (!cells[r.scorer]) {
        cells[r.scorer] = {};
        scorers.push(r.scorer);
      }
      cells[r.scorer]![run.id] = { passed: r.passed, failed: r.failed, skipped: r.skipped, rate: passRate(r.passed, r.failed) };
    }
  }
  return { columns, scorers, cells, pending: runs.length - done.length };
}

/** The best rate of a scorer row (to mark the leading run), or null when fewer than two runs were judged. */
export function bestRate(row: Record<string, MatrixCell> | undefined): number | null {
  const rates = Object.values(row ?? {})
    .map((c) => c.rate)
    .filter((r): r is number => r !== null);
  return rates.length > 1 ? Math.max(...rates) : null;
}

"use client";

import { FlaskConical } from "lucide-react";
import Link from "next/link";
import { DataTable, EmptyState, ErrorBanner, SkeletonRows, SlideOver, StatusPill, type Column } from "@/components/kit";
import { KeyValueList } from "@/components/patterns";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import type { EvaluationRun, ScorerCounts } from "@/lib/api/endpoints/ai-agents";
import { formatCount, formatTimestamp } from "@/lib/format";
import { Refusal } from "../agents/refusal";
import { formatRate, passRate } from "./matrix";
import { useRun } from "./queries";
import { describeScorer } from "./scorers";

export const RUN_STATE: Record<EvaluationRun["state"], { status: string; label: string }> = {
  pending: { status: "pending", label: "Pending" },
  running: { status: "running", label: "Running" },
  succeeded: { status: "succeeded", label: "Succeeded" },
  failed: { status: "failed", label: "Failed" },
  cancelled: { status: "cancelled", label: "Cancelled" },
};

export function RunStatePill({ state }: { state: EvaluationRun["state"] }) {
  return <StatusPill status={RUN_STATE[state].status} label={RUN_STATE[state].label} pulse={state === "running"} />;
}

const countColumns: Column<ScorerCounts>[] = [
  { id: "scorer", header: "Scorer", flex: true, cell: (r) => <span className="font-mono text-xs break-all text-ink">{r.scorer}</span> },
  { id: "rate", header: "Pass rate", numeric: true, cell: (r) => formatRate(passRate(r.passed, r.failed)) },
  { id: "passed", header: "Passed", numeric: true, cell: (r) => formatCount(r.passed) },
  { id: "failed", header: "Failed", numeric: true, cell: (r) => formatCount(r.failed) },
  { id: "skipped", header: "Skipped", numeric: true, cell: (r) => formatCount(r.skipped), headerHint: "Rows with nothing to judge (no expected answer, context or guidelines); not counted in the rate." },
];

/** One run in a right-side slide-over: state, setup, per-scorer counts, the results table and the job. */
export function RunDetail({ runId, onClose }: { runId: string | null; onClose: () => void }) {
  return (
    <SlideOver open={runId !== null} onOpenChange={(open) => (open ? null : onClose())} title="Evaluation run" icon={FlaskConical} width="lg">
      {runId ? <Body key={runId} runId={runId} /> : null}
    </SlideOver>
  );
}

function Body({ runId }: { runId: string }) {
  const { root } = useWorkspaceRoute();
  const run = useRun(runId);
  if (run.error)
    return (
      <Refusal error={run.error} privilege="CAN_VIEW" securable="this run's job" ask="Runs are visible to whoever may view their job: its creator, workspace admins and those it is shared with." onRetry={() => void run.refetch()} />
    );
  const data = run.data;
  if (!data) return <SkeletonRows rows={6} />;
  const results = data.results ?? [];
  return (
    <div className="flex flex-col gap-4">
      <KeyValueList
        items={[
          { label: "State", value: <RunStatePill state={data.state} /> },
          { label: "Label", value: data.label ?? "-", show: Boolean(data.label) },
          { label: "Dataset", value: data.dataset_table, mono: true },
          { label: "Candidate", value: data.candidate_endpoint, mono: true },
          { label: "Served version", value: data.candidate_entity ?? "-", mono: true, show: Boolean(data.candidate_entity) },
          { label: "Judge", value: data.judge_endpoint ?? "None", mono: Boolean(data.judge_endpoint) },
          { label: "Scorers", value: data.scorers.map(describeScorer).join(", ") },
          { label: "Rows", value: data.rows === null || data.rows === undefined ? `up to ${formatCount(data.max_rows ?? 500)}` : `${formatCount(data.rows)} scored${data.failed_rows ? `, ${formatCount(data.failed_rows)} failed` : ""}` },
          { label: "Results table", value: data.results_table, mono: true, copy: data.results_table },
          {
            label: "Job",
            value: (
              <Link href={`${root}/jobs/${encodeURIComponent(data.job_id)}`} className="font-mono text-xs break-all text-accent hover:underline">
                {data.job_id}
              </Link>
            ),
            copy: data.job_id,
          },
          { label: "Created", value: `${formatTimestamp(data.created_at)} by ${data.created_by}` },
        ]}
      />
      {data.error ? <ErrorBanner error={new Error(data.error)} /> : null}
      <section aria-label="Per-scorer counts" className="flex flex-col gap-1.5">
        <h3 className="text-xs font-semibold text-ink">Per scorer</h3>
        <DataTable
          aria-label="Scorer counts"
          columns={countColumns}
          rows={results}
          rowKey={(r) => r.scorer}
          empty={
            <EmptyState
              kind="no-data"
              compact
              title={data.state === "succeeded" ? "No counts" : "Counts arrive when the run succeeds"}
              description={`Answers, rationales and per-row verdicts stay in ${data.results_table}; read it from the SQL editor.`}
            />
          }
        />
        {results.length > 0 ? <p className="text-xs text-muted">Answers, rationales and per-row verdicts are in {data.results_table}; read it from the SQL editor.</p> : null}
      </section>
    </div>
  );
}

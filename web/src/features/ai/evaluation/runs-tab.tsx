"use client";

import { Plus } from "lucide-react";
import { useState } from "react";
import { Button, Card, DataTable, EmptyState, Select, type Column } from "@/components/kit";
import { useDrawer } from "@/features/catalog/shared/use-detail-tab";
import type { EvaluationRun } from "@/lib/api/endpoints/ai-agents";
import { formatTimestamp } from "@/lib/format";
import { useUrlState } from "@/lib/url-state";
import { formatRate, passRate } from "./matrix";
import { useDatasets, useRuns } from "./queries";
import { CreateRunPanel } from "./create-run-panel";
import { RunDetail, RunStatePill } from "./run-detail";

const RUN_DRAWER = "run:";
const ALL = "all";

/** Overall pass rate of a run over every scorer (passed / judged), or null. */
export function overallRate(run: EvaluationRun): number | null {
  const results = run.results ?? [];
  const passed = results.reduce((n, r) => n + r.passed, 0);
  const failed = results.reduce((n, r) => n + r.failed, 0);
  return passRate(passed, failed);
}

const columns: Column<EvaluationRun>[] = [
  {
    id: "run",
    header: "Run",
    flex: true,
    cell: (r) => (
      <span className="flex flex-col">
        <span className="font-medium break-all text-ink">{r.label || r.candidate_endpoint}</span>
        <span className="text-xs break-all text-muted">
          {r.label ? `${r.candidate_endpoint} - ` : ""}
          {r.dataset_table}
        </span>
      </span>
    ),
  },
  { id: "state", header: "State", cell: (r) => <RunStatePill state={r.state} />, sortValue: (r) => r.state },
  { id: "rate", header: "Pass rate", numeric: true, cell: (r) => (r.state === "succeeded" ? formatRate(overallRate(r)) : <span className="text-muted">-</span>), headerHint: "Passed over judged rows, every scorer together." },
  { id: "created", header: "Created", cell: (r) => <span className="text-xs whitespace-nowrap">{formatTimestamp(r.created_at)}</span>, sortValue: (r) => r.created_at, hideBelow: "sm" },
  { id: "by", header: "By", cell: (r) => <span className="text-xs break-all">{r.created_by}</span>, hideBelow: "md" },
];

/** Runs of the workspace (or one dataset, ?runs_dataset=), newest first; a run opens in a slide-over. */
export function RunsTab() {
  const { get, patch } = useUrlState();
  const { drawer, open, close } = useDrawer();
  const datasetId = get("runs_dataset") ?? "";
  const datasets = useDatasets();
  const runs = useRuns(datasetId);
  const [creating, setCreating] = useState(false);
  const openId = drawer?.startsWith(RUN_DRAWER) ? drawer.slice(RUN_DRAWER.length) : null;

  return (
    <>
      <Card
        flush
        title="Runs"
        count={runs.data?.length}
        actions={
          <div className="flex items-center gap-2">
            <Select
              size="sm"
              aria-label="Dataset filter"
              className="w-56"
              value={datasetId || ALL}
              onValueChange={(value) => patch({ runs_dataset: value === ALL ? null : value }, "replace")}
              options={[{ value: ALL, label: "Every dataset" }, ...(datasets.data ?? []).map((d) => ({ value: d.id, label: d.table }))]}
            />
            <Button size="sm" variant="primary" icon={Plus} onClick={() => setCreating(true)}>
              New run
            </Button>
          </div>
        }
      >
        <DataTable
          aria-label="Evaluation runs"
          urlPrefix="er_"
          columns={columns}
          rows={runs.data}
          rowKey={(r) => r.id}
          error={runs.error}
          onRetry={() => void runs.refetch()}
          onRowClick={(r) => open(`${RUN_DRAWER}${r.id}`)}
          activeKey={openId}
          empty={<EmptyState kind="no-data" title="No runs" description="Start a run to score an endpoint's answers on a dataset. Runs whose job you may not view are not listed." />}
        />
      </Card>
      <CreateRunPanel open={creating} onOpenChange={setCreating} datasetId={datasetId || undefined} onCreated={(run) => open(`${RUN_DRAWER}${run.id}`)} />
      <RunDetail runId={openId} onClose={close} />
    </>
  );
}

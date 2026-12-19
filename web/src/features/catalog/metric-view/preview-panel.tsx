"use client";

import { Play, Square } from "lucide-react";
import { useState } from "react";
import { Button, Card, Select } from "@/components/kit";
import { GatedButton } from "@/components/patterns";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import type { Access } from "@/features/permissions/use-access";
import { useInvalidateWarehouses, useWarehouses } from "@/features/sql/queries";
import { ResultsPanel } from "@/features/sql/results/results-panel";
import { useStatementRuns } from "@/features/sql/run/use-statement-runs";
import { WAREHOUSE_STATE } from "@/features/sql/warehouse/target-bar";
import type { MetricViewSpec } from "@/lib/api/endpoints/metric-views";
import { previewSql } from "./sample-query";

// Preview of a metric view: a sample query (first dimensions, first
// measures through MEASURE(), GROUP BY ALL) on a SQL warehouse the caller
// picks, run through the SQL editor's statement client (query gateway, data
// token) and shown in its results grid. It runs the saved definition.

const RUN = "metric-view-preview";

type Props = { fullName: string; spec: MetricViewSpec; access: Access };

export function PreviewPanel({ fullName, spec, access }: Props) {
  const { workspace } = useWorkspaceRoute();
  const warehouses = useWarehouses();
  const invalidate = useInvalidateWarehouses();
  const { runs, runWarehouse, cancel } = useStatementRuns(workspace.id, invalidate);
  const [picked, setPicked] = useState<string | null>(null);
  const list = warehouses.data ?? [];
  const chosen = list.find((w) => w.id === picked) ?? list.find((w) => w.state === "running") ?? list[0];
  const run = runs[RUN];
  const sql = previewSql(fullName, spec);
  const running = run?.phase === "running";

  const reason = !access.can.select
    ? `${access.missing("SELECT") ?? ""}${access.known ? ` ${access.ask}` : ""}`
    : !sql
      ? "The definition has no dimension or measure to show."
      : !chosen
        ? warehouses.isPending
          ? "Loading SQL warehouses..."
          : "No SQL warehouse you can use. Ask a workspace admin for CAN_USE on one."
        : "";

  return (
    <Card
      title="Preview"
      description="A sample query over the saved definition, read as you: every source needs your SELECT."
      actions={
        <div className="flex items-center gap-2">
          <div className="w-56">
            <Select
              aria-label="Warehouse"
              size="sm"
              value={chosen?.id ?? ""}
              onValueChange={setPicked}
              placeholder={warehouses.isPending ? "Loading warehouses..." : "No warehouse"}
              options={list.map((w) => ({ value: w.id, label: `${w.name} - ${WAREHOUSE_STATE[w.state].label.toLowerCase()}` }))}
            />
          </div>
          {running ? (
            <Button size="sm" icon={Square} loading={run?.cancelling} onClick={() => void cancel(RUN)}>
              Cancel
            </Button>
          ) : null}
          <GatedButton
            allowed={reason === ""}
            reason={reason}
            size="sm"
            variant="primary"
            icon={Play}
            loading={running}
            onClick={() => chosen && sql && void runWarehouse(RUN, { statement: sql, warehouse_id: chosen.id })}
          >
            Run preview
          </GatedButton>
        </div>
      }
    >
      <div className="flex flex-col gap-3">
        {sql ? <pre className="m-0 overflow-x-auto rounded-md bg-subtle px-3 py-2 font-mono text-[12px] whitespace-pre-wrap text-ink">{sql}</pre> : null}
        {run ? <ResultsPanel run={run} warehouse={chosen} /> : null}
      </div>
    </Card>
  );
}

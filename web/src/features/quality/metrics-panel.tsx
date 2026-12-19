"use client";

import { useState } from "react";
import { Card, EmptyState, Field, SegmentedControl, Select, Skeleton } from "@/components/kit";
import { datasetErrorCue } from "@/features/dashboards/run-dataset";
import { isApiError } from "@/lib/api/errors";
import type { QualityMonitor } from "@/lib/api/endpoints/quality";
import { DriftView, ModelView, ProfileView } from "./metric-views";
import { driftRequest, parseSlices, profileRequest, rowsOf, sliceLabel, slicesRequest, WHOLE_TABLE, type Selection } from "./metrics-sql";
import { useMetricRows, useQualityWarehouses } from "./queries";

// The monitor's metrics, read from its metric tables on a SQL warehouse the
// viewer picks (CAN_USE), as the viewer (SELECT on the metric tables). A
// missing warehouse or privilege is a cue naming it, never engine text.

type View = "profile" | "drift" | "model";

/** A failed metric read as a cue naming what is missing. */
export function metricsCue(error: unknown, monitor: QualityMonitor): { title: string; detail: string } {
  if (isApiError(error) && error.code === "PERMISSION_DENIED") {
    return {
      title: "You cannot read the metric tables",
      detail: `Reading them needs CAN_USE on the warehouse and SELECT on ${monitor.profile_metrics_table_name} and ${monitor.drift_metrics_table_name} (with USE CATALOG and USE SCHEMA). Ask the monitor's owner ${monitor.owner}.`,
    };
  }
  return datasetErrorCue(error);
}

function Cue({ error, monitor }: { error: unknown; monitor: QualityMonitor }) {
  const cue = metricsCue(error, monitor);
  return <EmptyState kind="no-permission" compact title={cue.title} description={cue.detail} />;
}

export function MetricsPanel({ monitor }: { monitor: QualityMonitor }) {
  const warehouses = useQualityWarehouses();
  const [chosen, setChosen] = useState<string | null>(null);
  const listed = warehouses.data ?? [];
  const warehouse = chosen ?? listed[0]?.id ?? null;
  const [view, setView] = useState<View>("profile");
  const [granularity, setGranularity] = useState<string | null>(null);
  const [sliceId, setSliceId] = useState("0");

  const slices = useMetricRows(warehouse, slicesRequest(monitor.profile_metrics_table_name));
  const found = parseSlices(slices.data ? rowsOf(slices.data) : []);
  const g = granularity && found.granularities.includes(granularity) ? granularity : (found.granularities[0] ?? null);
  const slice = found.slices[Number(sliceId)] ?? WHOLE_TABLE;
  const selection: Selection | null = g ? { granularity: g, slice } : null;
  const profile = useMetricRows(warehouse, selection && view !== "drift" ? profileRequest(monitor.profile_metrics_table_name, selection) : null);
  const drift = useMetricRows(warehouse, selection && view === "drift" ? driftRequest(monitor.drift_metrics_table_name, selection) : null);
  const inference = monitor.definition.inference_log;
  const alerts = monitor.definition.alerts ?? [];

  const views = [
    { value: "profile" as const, label: "Profile" },
    { value: "drift" as const, label: "Drift" },
    ...(inference ? [{ value: "model" as const, label: "Model" }] : []),
  ];

  let body;
  if (warehouses.isPending) body = <Skeleton className="h-40 w-full" />;
  else if (!warehouse) {
    body = <EmptyState kind="no-permission" compact title="No SQL warehouse to read with" description="The metrics are read on a SQL warehouse as you; you hold CAN_USE on none in this workspace. Ask a workspace admin." />;
  } else if (slices.error && !slices.data) body = <Cue error={slices.error} monitor={monitor} />;
  else if (slices.isPending) body = <Skeleton className="h-40 w-full" />;
  else if (!selection) {
    body = <EmptyState kind="no-data" compact title="No metrics yet" description="The metric tables are empty until the first refresh succeeds." />;
  } else {
    const result = view === "drift" ? drift : profile;
    if (result.error && !result.data) body = <Cue error={result.error} monitor={monitor} />;
    else if (!result.data) body = <Skeleton className="h-40 w-full" />;
    else {
      const rows = rowsOf(result.data);
      body = (
        <div className={result.isFetching ? "opacity-60 transition-opacity" : undefined}>
          {view === "profile" ? <ProfileView rows={rows} alerts={alerts} /> : null}
          {view === "drift" ? <DriftView rows={rows} alerts={alerts} /> : null}
          {view === "model" && inference ? <ModelView rows={rows} problemType={inference.problem_type} alerts={alerts} /> : null}
          {result.data.truncated ? <p className="mt-2 text-xs text-muted">Showing the first windows only; narrow the slice or granularity.</p> : null}
        </div>
      );
    }
  }

  return (
    <Card title="Metrics" description="Read from the metric tables on a SQL warehouse, as you.">
      <div className="flex flex-col gap-4">
        <div className="flex flex-wrap items-end gap-3">
          <SegmentedControl aria-label="Metrics view" value={view} onChange={setView} options={views} />
          <Field id="quality-warehouse" label="SQL warehouse">
            <Select
              id="quality-warehouse"
              aria-label="SQL warehouse"
              size="sm"
              value={warehouse ?? ""}
              onValueChange={setChosen}
              options={listed.map((w) => ({ value: w.id, label: w.name, hint: w.state }))}
              placeholder="No warehouse"
              disabled={listed.length === 0}
              className="w-52"
            />
          </Field>
          {found.granularities.length > 0 ? (
            <Field id="quality-granularity" label="Granularity">
              <Select id="quality-granularity" aria-label="Granularity" size="sm" value={g ?? ""} onValueChange={setGranularity} options={found.granularities.map((x) => ({ value: x, label: x }))} className="w-32" />
            </Field>
          ) : null}
          {found.slices.length > 1 ? (
            <Field id="quality-slice" label="Slice">
              <Select id="quality-slice" aria-label="Slice" size="sm" value={sliceId} onValueChange={setSliceId} options={found.slices.map((s, i) => ({ value: String(i), label: sliceLabel(s) }))} className="w-60" />
            </Field>
          ) : null}
        </div>
        {body}
      </div>
    </Card>
  );
}

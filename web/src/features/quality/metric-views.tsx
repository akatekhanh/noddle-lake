"use client";

import { useState, type ReactNode } from "react";
import { Chip, DataTable, EmptyState, Field, Select, type Column } from "@/components/kit";
import { CartesianChart } from "@/features/dashboards/charts/cartesian-chart";
import type { ChartData } from "@/features/dashboards/aggregate";
import { formatX } from "@/features/dashboards/scale";
import type { QualityMonitorAlert } from "@/lib/api/endpoints/quality";
import { alertHits, driftMetricsFor, parseTopValues, profiledColumns, toMs, windowChart, type Row, type TopValue } from "./metrics-sql";

// The Profile, Drift and Model views of the Quality tab: line charts over
// window start built from metric rows (dashboard chart components), with
// windows past an alert threshold counted and named next to the chart.

const TABLE = ":table";

function ChartCard({ title, data, note }: { title: string; data: ChartData; note?: ReactNode }) {
  return (
    <section aria-label={title} className="flex min-w-0 flex-col gap-2 rounded-lg border border-border bg-surface p-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h4 className="text-xs font-semibold text-ink">{title}</h4>
        {note}
      </div>
      {data.xs.length === 0 || data.series.length === 0 ? (
        <p className="py-6 text-center text-xs text-muted">No windows with a value yet.</p>
      ) : (
        <div className="h-44">
          <CartesianChart data={data} kind="line" label={title} />
        </div>
      )}
    </section>
  );
}

/** "2 windows past psi above 0.2" chips for the alerts that name this chart's metric. */
function AlertNote({ alerts, metric, column, data }: { alerts: QualityMonitorAlert[]; metric: string; column: string | null; data: ChartData }) {
  const hits = alertHits(alerts, metric, column, data);
  if (hits.length === 0) return null;
  return (
    <span className="flex flex-wrap gap-1">
      {hits.map((h, i) => (
        <Chip key={i} size="sm" tone={h.windows > 0 ? "accent" : "outline"} title={`Alert: ${h.alert.metric} ${h.alert.comparison === "gt" ? "above" : "below"} ${h.alert.threshold}`}>
          {h.windows === 1 ? "1 window" : `${h.windows} windows`} past {h.alert.comparison === "gt" ? ">" : "<"} {h.alert.threshold}
        </Chip>
      ))}
    </span>
  );
}

function Grid({ children }: { children: ReactNode }) {
  return <div className="grid gap-3 lg:grid-cols-2">{children}</div>;
}

const isColumn = (name: string) => (r: Row) => r.column_name === name && (r.metric_name === "" || r.metric_name === null || r.metric_name === undefined);

function TopValues({ rows, column }: { rows: Row[]; column: string }) {
  const latest = [...rows].filter(isColumn(column)).sort((a, b) => (toMs(b.window_start) ?? 0) - (toMs(a.window_start) ?? 0))[0];
  const values = parseTopValues(latest?.top_values);
  const cols: Column<TopValue & { i: number }>[] = [
    { id: "value", header: "Value", flex: true, cell: (v) => v.value },
    { id: "count", header: "Count", numeric: true, cell: (v) => v.count },
  ];
  const when = latest ? formatX(toMs(latest.window_start) ?? 0, "time") : "";
  return (
    <section aria-label="Top values" className="flex flex-col gap-2 rounded-lg border border-border bg-surface p-3">
      <h4 className="text-xs font-semibold text-ink">Top values{when ? ` (window ${when})` : ""}</h4>
      <DataTable aria-label={`Top values of ${column}`} density="compact" paged={false} columns={cols} rows={values.map((v, i) => ({ ...v, i }))} rowKey={(v) => String(v.i)} urlPrefix="qtv" empty={<EmptyState kind="no-data" compact description="No values recorded for the latest window." />} />
    </section>
  );
}

/** Profile charts of one column (or the table row and custom metrics). */
export function ProfileView({ rows, alerts }: { rows: Row[]; alerts: QualityMonitorAlert[] }) {
  const columns = profiledColumns(rows);
  const [picked, setPicked] = useState(TABLE);
  const column = picked === TABLE || columns.some((c) => c.name === picked) ? picked : TABLE;
  const dataType = columns.find((c) => c.name === column)?.dataType ?? "table";
  const customNames = [...new Set(rows.filter((r) => r.column_name === ":custom").map((r) => String(r.metric_name)))];
  const options = [{ value: TABLE, label: "Whole table" }, ...columns.map((c) => ({ value: c.name, label: c.name, hint: c.dataType }))];
  const match = isColumn(column);
  const count = windowChart(rows, [{ label: "rows", match: (r) => r.column_name === column && (column === TABLE ? r.data_type === "table" : match(r)), value: (r) => r.count }]);
  return (
    <div className="flex flex-col gap-3">
      <Field id="quality-profile-column" label="Column">
        <Select id="quality-profile-column" aria-label="Profile column" size="sm" value={column} onValueChange={setPicked} options={options} className="w-60" />
      </Field>
      <Grid>
        <ChartCard title={column === TABLE ? "Row count" : "Count"} data={count} note={<AlertNote alerts={alerts} metric="count" column={column === TABLE ? null : column} data={count} />} />
        {column === TABLE ? (
          customNames.map((name) => {
            const data = windowChart(rows, [{ label: name, match: (r) => r.column_name === ":custom" && r.metric_name === name, value: (r) => r.value }]);
            return <ChartCard key={name} title={`Custom metric ${name}`} data={data} note={<AlertNote alerts={alerts} metric={name} column={null} data={data} />} />;
          })
        ) : (
          <>
            <NullFraction rows={rows} column={column} alerts={alerts} />
            <ChartCard title="Distinct values" data={windowChart(rows, [{ label: "distinct", match, value: (r) => r.distinct_count }])} />
            {dataType === "numeric" ? (
              <ChartCard
                title="Mean and median"
                data={windowChart(rows, [
                  { label: "mean", match, value: (r) => r.mean },
                  { label: "median", match, value: (r) => r.p50 },
                ])}
              />
            ) : null}
          </>
        )}
      </Grid>
      {dataType === "categorical" ? <TopValues rows={rows} column={column} /> : null}
    </div>
  );
}

function NullFraction({ rows, column, alerts }: { rows: Row[]; column: string; alerts: QualityMonitorAlert[] }) {
  const data = windowChart(rows, [{ label: "null fraction", match: isColumn(column), value: (r) => r.null_fraction }]);
  return <ChartCard title="Null fraction" data={data} note={<AlertNote alerts={alerts} metric="null_fraction" column={column} data={data} />} />;
}

const DRIFT_LABELS: Record<string, string> = {
  psi: "Population stability index",
  js_distance: "Jensen-Shannon distance",
  chi_squared: "Chi-squared statistic",
  wasserstein: "Wasserstein distance",
  ks: "Kolmogorov-Smirnov statistic",
  mean_delta: "Mean delta",
  null_fraction_delta: "Null fraction delta",
};

/** Drift of one column over windows: against the previous window and the baseline. */
export function DriftView({ rows, alerts }: { rows: Row[]; alerts: QualityMonitorAlert[] }) {
  const columns = profiledColumns(rows);
  const [picked, setPicked] = useState("");
  const [pickedMetric, setPickedMetric] = useState("");
  if (columns.length === 0) return <EmptyState kind="no-data" compact title="No drift windows yet" description="Drift needs two windows, or a baseline table; it appears after the next refresh." />;
  const column = columns.find((c) => c.name === picked) ?? columns[0]!;
  const metrics = driftMetricsFor(column.dataType);
  const metric = metrics.includes(pickedMetric) ? pickedMetric : metrics[0]!;
  const of = (kind: string) => (r: Row) => r.column_name === column.name && r.drift_type === kind;
  const data = windowChart(rows, [
    { label: "vs previous window", match: of("consecutive"), value: (r) => r[metric] },
    { label: "vs baseline", match: of("baseline"), value: (r) => r[metric] },
  ]);
  const title = DRIFT_LABELS[metric] ?? metric;
  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap gap-3">
        <Field id="quality-drift-column" label="Column">
          <Select id="quality-drift-column" aria-label="Drift column" size="sm" value={column.name} onValueChange={setPicked} options={columns.map((c) => ({ value: c.name, label: c.name, hint: c.dataType }))} className="w-60" />
        </Field>
        <Field id="quality-drift-metric" label="Metric">
          <Select id="quality-drift-metric" aria-label="Drift metric" size="sm" value={metric} onValueChange={setPickedMetric} options={metrics.map((m) => ({ value: m, label: DRIFT_LABELS[m] ?? m }))} className="w-64" />
        </Field>
      </div>
      <ChartCard title={`${title} of ${column.name}`} data={data} note={<AlertNote alerts={alerts} metric={metric} column={column.name} data={data} />} />
    </div>
  );
}

const MODEL_METRICS: Record<string, string[]> = {
  classification: ["accuracy", "precision", "recall"],
  regression: ["mae", "rmse"],
};

/** Model quality, latency and tokens over windows (inference_log). */
export function ModelView({ rows, problemType, alerts }: { rows: Row[]; problemType: string; alerts: QualityMonitorAlert[] }) {
  const model = (name: string) => (r: Row) => r.column_name === ":model" && r.metric_name === name;
  const quality = MODEL_METRICS[problemType] ?? [];
  const qualityData = windowChart(rows, quality.map((m) => ({ label: m, match: model(m), value: (r: Row) => r.value })));
  const latency = windowChart(rows, [{ label: "mean latency (ms)", match: model("latency_mean"), value: (r) => r.value }]);
  const tokens = windowChart(rows, [{ label: "mean tokens", match: model("tokens_mean"), value: (r) => r.value }]);
  return (
    <Grid>
      <ChartCard
        title={problemType === "regression" ? "Error (labelled rows)" : "Quality (labelled rows)"}
        data={qualityData}
        note={quality.map((m) => <AlertNote key={m} alerts={alerts} metric={m} column={null} data={windowChart(rows, [{ label: m, match: model(m), value: (r) => r.value }])} />)}
      />
      <ChartCard title="Latency" data={latency} />
      <ChartCard title="Tokens" data={tokens} />
    </Grid>
  );
}

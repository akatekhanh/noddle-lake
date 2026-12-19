import type {
  Granularity,
  QualityMonitorAlert,
  QualityMonitorDefinition,
  QualityMonitorInferenceLog,
} from "@/lib/api/endpoints/quality";
import { parseCron } from "@/features/workflows/cron";

// The monitor setup form as plain data: the definition it edits
// (openapi QualityMonitorDefinition), the checks the browser can make
// before sending (the server checks everything again and names the field
// of any problem it finds), and the conversions both ways.

export type Mode = "snapshot" | "time_series" | "inference_log";
export type ProblemType = QualityMonitorInferenceLog["problem_type"];
export type ColumnClass = "numeric" | "temporal" | "categorical" | "other";

export const GRANULARITIES: Granularity[] = ["1 hour", "1 day", "1 week"];
export const MODES: { value: Mode; label: string; hint: string }[] = [
  { value: "snapshot", label: "Snapshot", hint: "Profile the whole table at each refresh." },
  { value: "time_series", label: "Time series", hint: "Windows by a timestamp column." },
  { value: "inference_log", label: "Inference log", hint: "Model requests: windows, model quality per model id." },
];
/** Metrics an alert may name besides custom metrics (openapi QualityMonitorAlert.metric). */
export const ALERT_METRICS = ["psi", "js_distance", "chi_squared", "wasserstein", "ks", "mean_delta", "null_fraction_delta", "null_fraction", "count"] as const;

export const MAX_SLICES = 10;
export const MAX_CUSTOM_METRICS = 20;
export const MAX_ALERTS = 50;
const METRIC_NAME = /^[a-z_][a-z0-9_]*$/;

export type CustomMetricRow = { name: string; definition: string };
export type AlertRow = { metric: string; column: string; comparison: "gt" | "lt"; threshold: string };

export type FormState = {
  mode: Mode;
  outputSchema: string;
  timestampCol: string;
  granularities: Granularity[];
  modelIdCol: string;
  predictionCol: string;
  labelCol: string;
  problemType: ProblemType;
  latencyCol: string;
  tokenCols: string[];
  slicingExprs: string[];
  /** Empty: every column of a supported type. */
  columns: string[];
  baselineTable: string;
  scheduled: boolean;
  cron: string;
  timezone: string;
  paused: boolean;
  customMetrics: CustomMetricRow[];
  alerts: AlertRow[];
};

/** A table column as the form needs it. */
export type FormColumn = { name: string; type: string };

/** The class of a catalog column type (type_name or type_text). */
export function columnClass(type: string): ColumnClass {
  const t = type.toUpperCase();
  if (/^(BYTE|SHORT|INT|INTEGER|LONG|BIGINT|FLOAT|DOUBLE|DECIMAL|NUMERIC|TINYINT|SMALLINT)/.test(t)) return "numeric";
  if (/^(DATE|TIMESTAMP)/.test(t)) return "temporal";
  if (/^(STRING|VARCHAR|CHAR|BOOLEAN|UUID)/.test(t)) return "categorical";
  return "other";
}

export function columnsOf(columns: FormColumn[], cls: ColumnClass): string[] {
  return columns.filter((c) => columnClass(c.type) === cls).map((c) => c.name);
}

/** A blank form for a table: the first date/time column as the timestamp, daily windows. */
export function emptyForm(columns: FormColumn[], outputSchema: string): FormState {
  const temporal = columnsOf(columns, "temporal");
  return {
    mode: temporal.length > 0 ? "time_series" : "snapshot",
    outputSchema,
    timestampCol: temporal[0] ?? "",
    granularities: ["1 day"],
    modelIdCol: "",
    predictionCol: "",
    labelCol: "",
    problemType: "classification",
    latencyCol: "",
    tokenCols: [],
    slicingExprs: [],
    columns: [],
    baselineTable: "",
    scheduled: false,
    cron: "0 6 * * *",
    timezone: "UTC",
    paused: false,
    customMetrics: [],
    alerts: [],
  };
}

/** The form of a saved definition. */
export function fromDefinition(def: QualityMonitorDefinition, columns: FormColumn[]): FormState {
  const base = emptyForm(columns, def.output_schema_name ?? "");
  const windows = def.time_series ?? def.inference_log;
  const inference = def.inference_log;
  return {
    ...base,
    mode: def.inference_log ? "inference_log" : def.time_series ? "time_series" : "snapshot",
    timestampCol: windows?.timestamp_col ?? base.timestampCol,
    granularities: [...(windows?.granularities ?? base.granularities)],
    modelIdCol: inference?.model_id_col ?? "",
    predictionCol: inference?.prediction_col ?? "",
    labelCol: inference?.label_col ?? "",
    problemType: inference?.problem_type ?? "classification",
    latencyCol: inference?.latency_col ?? "",
    tokenCols: [...(inference?.token_cols ?? [])],
    slicingExprs: [...(def.slicing_exprs ?? [])],
    columns: [...(def.columns ?? [])],
    baselineTable: def.baseline_table_name ?? "",
    scheduled: Boolean(def.schedule),
    cron: def.schedule?.cron ?? base.cron,
    timezone: def.schedule?.timezone ?? "UTC",
    paused: def.schedule?.paused ?? false,
    customMetrics: (def.custom_metrics ?? []).map((m) => ({ ...m })),
    alerts: (def.alerts ?? []).map((a) => ({ metric: a.metric, column: a.column ?? "", comparison: a.comparison, threshold: String(a.threshold) })),
  };
}

const trimmed = (values: string[]) => values.map((v) => v.trim()).filter((v) => v !== "");
const orNull = (v: string) => (v.trim() === "" ? null : v.trim());

/** The definition the form describes (blank rows dropped). */
export function toDefinition(form: FormState): QualityMonitorDefinition {
  const def: QualityMonitorDefinition = {
    output_schema_name: form.outputSchema.trim(),
    slicing_exprs: trimmed(form.slicingExprs),
    columns: [...form.columns],
    baseline_table_name: orNull(form.baselineTable),
    custom_metrics: form.customMetrics
      .filter((m) => m.name.trim() !== "" || m.definition.trim() !== "")
      .map((m) => ({ name: m.name.trim(), definition: m.definition.trim() })),
    schedule: form.scheduled ? { cron: form.cron.trim(), timezone: form.timezone.trim() || "UTC", paused: form.paused } : null,
    alerts: form.alerts
      .filter((a) => a.metric.trim() !== "")
      .map((a): QualityMonitorAlert => ({ metric: a.metric.trim(), column: orNull(a.column), comparison: a.comparison, threshold: Number(a.threshold) })),
  };
  if (form.mode === "snapshot") def.snapshot = {};
  if (form.mode === "time_series") def.time_series = { timestamp_col: form.timestampCol, granularities: [...form.granularities] };
  if (form.mode === "inference_log") {
    def.inference_log = {
      timestamp_col: form.timestampCol,
      granularities: [...form.granularities],
      model_id_col: form.modelIdCol,
      prediction_col: form.predictionCol,
      label_col: orNull(form.labelCol),
      problem_type: form.problemType,
      latency_col: orNull(form.latencyCol),
      token_cols: [...form.tokenCols],
    };
  }
  return def;
}

export type FormErrors = Partial<Record<"outputSchema" | "timestampCol" | "granularities" | "modelIdCol" | "predictionCol" | "baselineTable" | "cron" | "slicing" | "customMetrics" | "alerts", string>>;

/**
 * What the browser can tell is wrong before sending. Expression syntax,
 * aggregates and column references are the server's to check (it names the
 * field); here only presence, shapes and the cron expression.
 */
export function validateForm(form: FormState, opts: { catalog: string; creating: boolean }): FormErrors {
  const errors: FormErrors = {};
  if (opts.creating && form.outputSchema.trim() === "") errors.outputSchema = "Choose the schema the metric tables go to.";
  if (form.mode !== "snapshot") {
    if (form.timestampCol === "") errors.timestampCol = "Choose a date or timestamp column.";
    if (form.granularities.length === 0) errors.granularities = "Choose at least one granularity.";
  }
  if (form.mode === "inference_log") {
    if (form.modelIdCol === "") errors.modelIdCol = "Choose the model id column.";
    if (form.predictionCol === "") errors.predictionCol = "Choose the prediction column.";
  }
  const baseline = form.baselineTable.trim();
  if (baseline !== "") {
    const parts = baseline.split(".");
    if (parts.length !== 3 || parts.some((p) => p === "")) errors.baselineTable = "Use catalog.schema.table.";
    else if (parts[0] !== opts.catalog) errors.baselineTable = `The baseline must be in catalog ${opts.catalog}, like the table.`;
  }
  if (form.scheduled) {
    const parsed = parseCron(form.cron);
    if (!parsed.ok) errors.cron = parsed.error;
  }
  if (trimmed(form.slicingExprs).length > MAX_SLICES) errors.slicing = `At most ${MAX_SLICES} slicing expressions.`;
  const names = new Set<string>();
  for (const m of form.customMetrics) {
    if (m.name.trim() === "" && m.definition.trim() === "") continue;
    if (!METRIC_NAME.test(m.name.trim())) {
      errors.customMetrics = `Custom metric names are lower-case identifiers (letters, digits, underscores): "${m.name.trim()}".`;
      break;
    }
    if (names.has(m.name.trim())) {
      errors.customMetrics = `The custom metric name ${m.name.trim()} is used twice.`;
      break;
    }
    names.add(m.name.trim());
    if (m.definition.trim() === "") {
      errors.customMetrics = `Give ${m.name.trim()} an aggregate SQL expression.`;
      break;
    }
  }
  for (const a of form.alerts) {
    if (a.metric.trim() === "") continue;
    if (a.threshold.trim() === "" || !Number.isFinite(Number(a.threshold))) {
      errors.alerts = `The ${a.metric} alert needs a numeric threshold.`;
      break;
    }
  }
  return errors;
}

/** "Time series on event_time, 1 hour and 1 day" - the mode in words. */
export function describeMode(def: QualityMonitorDefinition): string {
  if (def.inference_log) {
    const l = def.inference_log;
    return `Inference log on ${l.timestamp_col} (${l.granularities.join(", ")}), ${l.problem_type}, model id ${l.model_id_col}`;
  }
  if (def.time_series) return `Time series on ${def.time_series.timestamp_col} (${def.time_series.granularities.join(", ")})`;
  return "Snapshot of the whole table";
}

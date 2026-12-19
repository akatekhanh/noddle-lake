import { columnClass, emptyForm, fromDefinition, toDefinition, validateForm, type FormColumn } from "./form-model";

const COLUMNS: FormColumn[] = [
  { name: "id", type: "LONG" },
  { name: "event_time", type: "TIMESTAMP" },
  { name: "region", type: "STRING" },
  { name: "amount", type: "DECIMAL(10,2)" },
  { name: "tags", type: "ARRAY" },
];

describe("quality monitor form model", () => {
  it("classifies catalog column types", () => {
    expect(COLUMNS.map((c) => columnClass(c.type))).toEqual(["numeric", "temporal", "categorical", "numeric", "other"]);
  });

  it("starts as a daily time series on the first timestamp column", () => {
    const form = emptyForm(COLUMNS, "quality");
    expect(form.mode).toBe("time_series");
    expect(form.timestampCol).toBe("event_time");
    expect(toDefinition(form)).toEqual({
      output_schema_name: "quality",
      time_series: { timestamp_col: "event_time", granularities: ["1 day"] },
      slicing_exprs: [],
      columns: [],
      baseline_table_name: null,
      custom_metrics: [],
      schedule: null,
      alerts: [],
    });
    expect(emptyForm([{ name: "id", type: "LONG" }], "").mode).toBe("snapshot");
  });

  it("round-trips an inference log definition, dropping blank rows", () => {
    const def = {
      output_schema_name: "mon",
      inference_log: {
        timestamp_col: "event_time",
        granularities: ["1 hour" as const, "1 day" as const],
        model_id_col: "region",
        prediction_col: "id",
        label_col: null,
        problem_type: "regression" as const,
        latency_col: "amount",
        token_cols: ["id"],
      },
      slicing_exprs: ["region"],
      columns: ["amount"],
      baseline_table_name: "c.s.base",
      custom_metrics: [{ name: "avg_amount", definition: "avg(amount)" }],
      schedule: { cron: "0 6 * * *", timezone: "UTC", paused: true },
      alerts: [{ metric: "psi", column: null, comparison: "gt" as const, threshold: 0.2 }],
    };
    const form = fromDefinition(def, COLUMNS);
    expect(form.mode).toBe("inference_log");
    form.slicingExprs.push("  ");
    form.customMetrics.push({ name: "", definition: "" });
    expect(toDefinition(form)).toEqual(def);
  });

  it("checks presence, names, thresholds, the baseline catalog and cron", () => {
    const form = { ...emptyForm(COLUMNS, ""), granularities: [], baselineTable: "other.s.t", scheduled: true, cron: "nope" };
    form.customMetrics = [{ name: "Bad Name", definition: "sum(x)" }];
    form.alerts = [{ metric: "psi", column: "", comparison: "gt", threshold: "high" }];
    const errors = validateForm(form, { catalog: "c", creating: true });
    expect(errors.outputSchema).toMatch(/Choose the schema/);
    expect(errors.granularities).toMatch(/at least one/);
    expect(errors.baselineTable).toBe("The baseline must be in catalog c, like the table.");
    expect(errors.cron).toBeTruthy();
    expect(errors.customMetrics).toMatch(/lower-case identifiers/);
    expect(errors.alerts).toMatch(/numeric threshold/);
    // Editing keeps the output schema; a clean form has no errors.
    expect(validateForm(emptyForm(COLUMNS, ""), { catalog: "c", creating: false })).toEqual({});
  });

  it("asks for the inference columns", () => {
    const form = { ...emptyForm(COLUMNS, "s"), mode: "inference_log" as const };
    const errors = validateForm(form, { catalog: "c", creating: true });
    expect(errors.modelIdCol).toBeTruthy();
    expect(errors.predictionCol).toBeTruthy();
  });
});

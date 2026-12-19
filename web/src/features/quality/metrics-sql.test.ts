import { alertHits, driftRequest, parseSlices, parseTopValues, profileRequest, quotedTable, rowsOf, toMs, windowChart, WHOLE_TABLE } from "./metrics-sql";

describe("metric table statements", () => {
  it("quotes the table and binds every value", () => {
    expect(quotedTable('c.s."odd"_profile_metrics')).toBe('"c"."s"."""odd""_profile_metrics"');
    const sel = { granularity: "1 day", slice: { key: "region", value: "it's" } };
    const req = profileRequest("c.s.t_profile_metrics", sel);
    expect(req.statement).toContain('FROM "c"."s"."t_profile_metrics" WHERE granularity = :g AND slice_key = :sk AND slice_value = :sv');
    expect(req.statement).not.toContain("it's");
    expect(req.statement).toMatch(/LIMIT 2000$/);
    expect(req.parameters).toEqual([
      { name: "g", value: "1 day" },
      { name: "sk", value: "region" },
      { name: "sv", value: "it's" },
    ]);
    expect(driftRequest("c.s.t_drift_metrics", { granularity: "1 day", slice: WHOLE_TABLE }).statement).toContain('"c"."s"."t_drift_metrics"');
  });

  it("reads warehouse timestamps as UTC", () => {
    expect(toMs("2026-12-01 00:00:00")).toBe(Date.UTC(2026, 11, 1));
    expect(toMs("2026-12-01T00:00:00+01:00")).toBe(Date.UTC(2026, 10, 30, 23));
    expect(toMs(null)).toBeNull();
  });

  it("lists slices with the whole table first", () => {
    const found = parseSlices([
      { granularity: "1 day", slice_key: "region", slice_value: "eu" },
      { granularity: "1 day", slice_key: "", slice_value: "" },
      { granularity: "1 hour", slice_key: "", slice_value: "" },
    ]);
    expect(found.granularities).toEqual(["1 day", "1 hour"]);
    expect(found.slices).toEqual([WHOLE_TABLE, { key: "region", value: "eu" }]);
  });

  it("shapes rows into window series and counts alert windows", () => {
    const result = {
      columns: [
        { name: "window_start", type: "TIMESTAMP" },
        { name: "column_name", type: "VARCHAR" },
        { name: "drift_type", type: "VARCHAR" },
        { name: "psi", type: "DOUBLE" },
      ],
      rows: [
        ["2026-12-02 00:00:00", "a", "consecutive", 0.3],
        ["2026-12-01 00:00:00", "a", "baseline", 0.05],
        ["2026-12-02 00:00:00", "a", "baseline", 0.1],
      ],
      row_count: 3,
      truncated: false,
    };
    const rows = rowsOf(result);
    const chart = windowChart(rows, [
      { label: "vs previous window", match: (r) => r.drift_type === "consecutive", value: (r) => r.psi },
      { label: "vs baseline", match: (r) => r.drift_type === "baseline", value: (r) => r.psi },
    ]);
    expect(chart.xs).toEqual([Date.UTC(2026, 11, 1), Date.UTC(2026, 11, 2)]);
    expect(chart.series.map((s) => s.values)).toEqual([
      [null, 0.3],
      [0.05, 0.1],
    ]);
    const hits = alertHits(
      [
        { metric: "psi", column: null, comparison: "gt", threshold: 0.2 },
        { metric: "psi", column: "b", comparison: "gt", threshold: 0 },
        { metric: "ks", column: null, comparison: "gt", threshold: 0 },
      ],
      "psi",
      "a",
      chart,
    );
    expect(hits).toEqual([{ alert: { metric: "psi", column: null, comparison: "gt", threshold: 0.2 }, windows: 1 }]);
  });

  it("parses top values defensively", () => {
    expect(parseTopValues('[{"value":"a","count":3},{"value":null,"count":"2"},{"bad":1}]')).toEqual([
      { value: "a", count: 3 },
      { value: "null", count: 2 },
    ]);
    expect(parseTopValues("not json")).toEqual([]);
    expect(parseTopValues(null)).toEqual([]);
  });
});

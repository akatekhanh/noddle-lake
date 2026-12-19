import type { QueryResult } from "@/lib/gateway/run-query";
import { combine, toChartData, toKpi, toSlices } from "./aggregate";

const result: QueryResult = {
  columns: [
    { name: "day", type: "DATE" },
    { name: "region", type: "VARCHAR" },
    { name: "amount", type: "DECIMAL(10,2)" },
  ],
  rows: [
    ["2026-01-02", "eu", "10.5"],
    ["2026-01-01", "eu", 4],
    ["2026-01-01", "us", 6],
    ["2026-01-02", "us", null],
    ["2026-01-02", "eu", 1.5],
  ],
  row_count: 5,
  truncated: false,
};

describe("aggregation", () => {
  it("combines groups by sum, avg, count, min, max and first", () => {
    expect(combine([1, 2, null, 3], "sum", 4)).toBe(6);
    expect(combine([1, 2, null, 3], "avg", 4)).toBe(2);
    expect(combine([1, 2, null], "count", 3)).toBe(3);
    expect(combine([5, 2], "min", 2)).toBe(2);
    expect(combine([5, 2], "max", 2)).toBe(5);
    expect(combine([5, 2], "none", 2)).toBe(5);
    expect(combine([null], "sum", 1)).toBeNull();
  });

  it("splits series by the color column and orders time x ascending", () => {
    const data = toChartData(result, { x: "day", y: ["amount"], color: "region", agg: "sum" });
    expect(data.xKind).toBe("time");
    expect(data.xs).toEqual([Date.parse("2026-01-01"), Date.parse("2026-01-02")]);
    expect(data.series.map((s) => s.label)).toEqual(["eu", "us"]);
    expect(data.series[0]!.values).toEqual([4, 12]);
    expect(data.series[1]!.values).toEqual([6, null]);
  });

  it("folds series past the sixth into Other", () => {
    const many: QueryResult = { ...result, rows: ["a", "b", "c", "d", "e", "f", "g", "h", "i"].map((r, i) => ["2026-01-01", r, i + 1]) };
    const data = toChartData(many, { x: "day", y: ["amount"], color: "region", agg: "sum" });
    expect(data.series.map((s) => s.label)).toEqual(["a", "b", "c", "d", "e", "f", "Other"]);
    expect(data.series[6]!.values).toEqual([7 + 8 + 9]);
    expect(data.folded).toBe(3);
  });

  it("gives counters and pie slices", () => {
    expect(toKpi(result, { y: ["amount"], agg: "sum" })).toBe(22);
    expect(toKpi(result, { agg: "count" })).toBe(5);
    expect(toSlices(result, { x: "region", y: ["amount"], agg: "sum" })).toEqual([
      { label: "eu", value: 16 },
      { label: "us", value: 6 },
    ]);
  });
});

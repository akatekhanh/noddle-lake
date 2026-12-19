import type { QueryResult } from "@/lib/gateway/run-query";
import { cellKey, endsWithOrderBy, passRate, scoreBenchmark, type Outcome } from "./score";

function rows(cols: string[], data: unknown[][], truncated = false): Outcome {
  const result: QueryResult = { columns: cols.map((name) => ({ name, type: "VARCHAR" })), rows: data, row_count: data.length, truncated };
  return { result };
}

describe("endsWithOrderBy", () => {
  it.each([
    ["SELECT a FROM t ORDER BY a", true],
    ["select a from t order by a desc;  \n", true],
    ["SELECT a FROM t ORDER BY a LIMIT 10", true],
    ["SELECT a FROM t", false],
    ["SELECT * FROM (SELECT a FROM t ORDER BY a) s", false],
    ["SELECT a, row_number() OVER (ORDER BY a) FROM t", false],
    ["WITH x AS (SELECT a FROM t ORDER BY a) SELECT a FROM x", false],
    ["SELECT 'order by' AS a FROM t", false],
  ])("%s -> %s", (sql, expected) => {
    expect(endsWithOrderBy(sql)).toBe(expected);
  });
});

describe("scoreBenchmark", () => {
  it("passes the same rows in another order when the expected SQL has no ORDER BY", () => {
    const s = scoreBenchmark("SELECT region, n FROM t", rows(["region", "n"], [["eu", 1], ["us", 2]]), rows(["r", "c"], [["us", 2], ["eu", 1]]));
    expect(s).toEqual({ pass: true, reason: null, ordered: false });
  });

  it("fails rows in another order when the expected SQL ends with ORDER BY", () => {
    const s = scoreBenchmark("SELECT region, n FROM t ORDER BY n;", rows(["region", "n"], [["eu", 1], ["us", 2]]), rows(["region", "n"], [["us", 2], ["eu", 1]]));
    expect(s.pass).toBe(false);
    expect(s.ordered).toBe(true);
    expect(s.reason).toMatch(/Row 1 differs/);
  });

  it("compares numbers by value and text after trimming", () => {
    const s = scoreBenchmark("SELECT 1", rows(["a", "b", "c"], [[1, "1.0", " eu "]]), rows(["a", "b", "c"], [["1.0", 1, "eu"]]));
    expect(s.pass).toBe(true);
    expect(cellKey("1e3")).toBe(cellKey(1000));
    expect(cellKey(null)).not.toBe(cellKey("null"));
  });

  it("fails on a different column count", () => {
    const s = scoreBenchmark("SELECT a", rows(["a"], [[1]]), rows(["a", "b"], [[1, 2]]));
    expect(s.pass).toBe(false);
    expect(s.reason).toBe("Column count differs: expected 1, generated 2.");
  });

  it("treats rows as a multiset: duplicates must match in number", () => {
    const expected = rows(["a"], [["x"], ["x"], ["y"]]);
    expect(scoreBenchmark("SELECT a FROM t", expected, rows(["a"], [["y"], ["x"], ["x"]])).pass).toBe(true);
    const wrong = scoreBenchmark("SELECT a FROM t", expected, rows(["a"], [["x"], ["y"], ["y"]]));
    expect(wrong.pass).toBe(false);
    expect(wrong.reason).toMatch(/1 generated row not in the expected result/);
    expect(scoreBenchmark("SELECT a FROM t", expected, rows(["a"], [["x"], ["y"]])).reason).toMatch(/Row count differs/);
  });

  it("fails with the reason of a generation or statement error", () => {
    expect(scoreBenchmark("SELECT 1", rows(["a"], [[1]]), { error: "No SQL was generated." })).toMatchObject({ pass: false, reason: "No SQL was generated." });
    expect(scoreBenchmark("SELECT 1", { error: "Permission denied: SELECT" }, rows(["a"], [[1]])).reason).toBe("Expected SQL failed: Permission denied: SELECT");
    expect(scoreBenchmark("SELECT 1", rows(["a"], [[1]], true), rows(["a"], [[1]])).pass).toBe(false);
  });

  it("computes the pass rate", () => {
    expect(passRate([])).toBeNull();
    expect(passRate([{ pass: true }, { pass: false }, { pass: true }, { pass: true }])).toBe(0.75);
  });
});

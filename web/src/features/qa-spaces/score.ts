import type { QueryResult } from "@/lib/gateway/run-query";

// Benchmark scoring (business-spec ai.qa_spaces): a benchmark passes when
// its generated SQL and its expected SQL, both run as the curator, return
// the same result set - the same number of columns and the same multiset
// of rows. Values compare as text after trimming, numbers by value ("1.0"
// equals "1"); rows compare in order only when the expected SQL ends with
// an ORDER BY clause. Nothing is stored; the pass rate is shown only.

/** One side of a benchmark: the rows, or why there are none (a generation or statement error). */
export type Outcome = { result: QueryResult } | { error: string };

export type BenchmarkScore = { pass: boolean; reason: string | null; ordered: boolean };

const NUMBER = /^[+-]?(\d+(\.\d*)?|\.\d+)([eE][+-]?\d+)?$/;

/** A cell as the text it compares by. */
export function cellKey(v: unknown): string {
  if (v === null || v === undefined) return "\u0000null";
  if (typeof v === "number") return Number.isFinite(v) ? `n:${String(v === 0 ? 0 : v)}` : `s:${String(v)}`;
  if (typeof v === "bigint") return `n:${String(Number(v))}`;
  if (typeof v === "boolean") return `s:${String(v)}`;
  if (typeof v === "object") return `s:${JSON.stringify(v)}`;
  const text = String(v).trim();
  if (NUMBER.test(text)) {
    const n = Number(text);
    if (Number.isFinite(n)) return `n:${String(n === 0 ? 0 : n)}`;
  }
  return `s:${text}`;
}

function rowKey(row: readonly unknown[]): string {
  return JSON.stringify(row.map(cellKey));
}

/** Quoted strings and comments blanked, so their parentheses and words do not count. */
function stripLiterals(sql: string): string {
  return sql
    .replace(/--[^\n]*/g, " ")
    .replace(/\/\*[\s\S]*?\*\//g, " ")
    .replace(/'(?:[^']|'')*'/g, "''")
    .replace(/"(?:[^"]|"")*"/g, '""');
}

/**
 * Whether the statement ends with a top-level ORDER BY clause (a trailing
 * semicolon and whitespace ignored; LIMIT / OFFSET may follow it). An ORDER
 * BY inside a subquery, a CTE or a window is not the statement's.
 */
export function endsWithOrderBy(sql: string): boolean {
  const s = stripLiterals(sql).replace(/[\s;]+$/u, "");
  const all = [...s.matchAll(/\border\s+by\b/gi)];
  const last = all[all.length - 1];
  if (!last) return false;
  const tail = s.slice(last.index + last[0].length);
  let depth = 0;
  for (const ch of tail) {
    if (ch === "(") depth += 1;
    else if (ch === ")") depth -= 1;
    if (depth < 0) return false;
  }
  if (depth !== 0) return false;
  return !/\b(select|from|where|group\s+by|having|union|intersect|except|window)\b/i.test(tail);
}

const plural = (n: number, word: string) => `${n.toLocaleString("en-US")} ${word}${n === 1 ? "" : "s"}`;

/** Scores one benchmark from its expected and generated outcomes. */
export function scoreBenchmark(expectedSql: string, expected: Outcome, generated: Outcome): BenchmarkScore {
  const ordered = endsWithOrderBy(expectedSql);
  const fail = (reason: string): BenchmarkScore => ({ pass: false, reason, ordered });
  if ("error" in generated) return fail(generated.error);
  if ("error" in expected) return fail(`Expected SQL failed: ${expected.error}`);
  const a = expected.result;
  const b = generated.result;
  if (a.truncated || b.truncated) return fail("A result has more rows than the console compares; benchmark a smaller result.");
  if (a.columns.length !== b.columns.length) {
    return fail(`Column count differs: expected ${a.columns.length}, generated ${b.columns.length}.`);
  }
  if (a.rows.length !== b.rows.length) {
    return fail(`Row count differs: expected ${plural(a.rows.length, "row")}, generated ${plural(b.rows.length, "row")}.`);
  }
  if (ordered) {
    const at = a.rows.findIndex((row, i) => rowKey(row) !== rowKey(b.rows[i]!));
    return at < 0 ? { pass: true, reason: null, ordered } : fail(`Row ${at + 1} differs (the expected SQL orders its rows).`);
  }
  const counts = new Map<string, number>();
  for (const row of a.rows) counts.set(rowKey(row), (counts.get(rowKey(row)) ?? 0) + 1);
  let missing = 0;
  for (const row of b.rows) {
    const key = rowKey(row);
    const left = counts.get(key) ?? 0;
    if (left === 0) missing += 1;
    else counts.set(key, left - 1);
  }
  return missing === 0 ? { pass: true, reason: null, ordered } : fail(`${plural(missing, "generated row")} not in the expected result.`);
}

/** Share of passing scores, 0..1 (null with none). */
export function passRate(scores: readonly Pick<BenchmarkScore, "pass">[]): number | null {
  if (scores.length === 0) return null;
  return scores.filter((s) => s.pass).length / scores.length;
}

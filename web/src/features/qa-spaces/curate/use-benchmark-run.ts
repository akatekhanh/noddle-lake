"use client";

import { useCallback, useRef, useState } from "react";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import type { QaBenchmarkAnswer, QaDefinition } from "../api";
import { runQaBenchmarks } from "../gateway";
import { BENCHMARK_ROW_LIMIT, errorLine, runQaSql, sqlRequest } from "../run-sql";
import { scoreBenchmark, type BenchmarkScore, type Outcome } from "../score";

// A benchmark run (AC-AI16-04): the AI gateway answers every benchmark
// question as the curator (runQaBenchmarks returns the generated SQL);
// the console then runs generated and expected SQL on the space's
// warehouse through the query gateway as the curator and scores each
// (scoreBenchmark). Nothing is stored; the scores live in this view.

export type BenchmarkRow = QaBenchmarkAnswer & { score: BenchmarkScore | null };

/** A trusted answer's parameters, bound with their defaults (older gateways send none: match the trusted query). */
function parametersFor(def: QaDefinition, answer: QaBenchmarkAnswer) {
  if (!answer.trusted || !answer.generated_sql) return [];
  if (answer.parameters && answer.parameters.length > 0) return answer.parameters;
  const sql = answer.generated_sql.trim();
  return def.trusted_queries?.find((q) => q.sql.trim() === sql)?.parameters ?? [];
}

export function useBenchmarkRun(spaceId: string, def: QaDefinition) {
  const { workspace } = useWorkspaceRoute();
  const [rows, setRows] = useState<BenchmarkRow[] | null>(null);
  const [running, setRunning] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const generation = useRef(0);

  const run = useCallback(async () => {
    const warehouseId = def.warehouse_id;
    if (!warehouseId) return;
    const mine = ++generation.current;
    setRunning(true);
    setError(null);
    setRows(null);
    try {
      const answers = await runQaBenchmarks(workspace.name, spaceId);
      if (mine !== generation.current) return;
      setRows(answers.map((a) => ({ ...a, score: null })));
      const outcome = async (sql: string, params: ReturnType<typeof parametersFor>): Promise<Outcome> => {
        try {
          return { result: await runQaSql(workspace.name, warehouseId, sqlRequest(sql, params), BENCHMARK_ROW_LIMIT) };
        } catch (e) {
          return { error: errorLine(e) };
        }
      };
      for (const answer of answers) {
        const generated: Outcome = answer.generated_sql
          ? await outcome(answer.generated_sql, parametersFor(def, answer))
          : { error: answer.error_message ? `No SQL was generated: ${answer.error_message}` : "No SQL was generated." };
        const expected = await outcome(answer.expected_sql, []);
        const score = scoreBenchmark(answer.expected_sql, expected, generated);
        if (mine !== generation.current) return;
        setRows((all) => all?.map((r) => (r.index === answer.index ? { ...r, score } : r)) ?? null);
      }
    } catch (e) {
      if (mine === generation.current) setError(e);
    } finally {
      if (mine === generation.current) setRunning(false);
    }
  }, [def, spaceId, workspace.name]);

  return { rows, running, error, run };
}

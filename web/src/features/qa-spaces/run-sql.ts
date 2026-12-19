import { contract } from "@/generated/contract";
import { executeStatement, getStatement, isFinished, type ExecuteStatement, type Statement } from "@/lib/api/endpoints/warehouse";
import { ApiError, describeError, isApiError } from "@/lib/api/errors";
import type { QueryResult } from "@/lib/gateway/run-query";
import type { QaParameter } from "./api";

// An answer's SQL runs in the browser (data_paths.qa_space_answer): on the
// space's SQL warehouse through the query gateway with the asker's data
// token - executeStatement, then getStatement until it finishes - exactly
// the dashboards' path, so SELECT, row filters, column masks and CAN_USE
// apply to the asker. Trusted query parameters bind with their defaults
// as named statement parameters, never spliced into the SQL text.

export type StatementParameter = NonNullable<ExecuteStatement["parameters"]>[number];
export type SqlRequest = { statement: string; parameters: StatementParameter[] };

/** Rows a benchmark compares at most (larger results fail as too large). */
export const BENCHMARK_ROW_LIMIT = 10000;
/** Rows an old answer shows when it is re-run (the live result event names its own). */
export const DEFAULT_ANSWER_ROWS = 1000;

const SUBMIT_WAIT_SECONDS = 5;
const POLL_DELAYS_MS = [250, 500, 1000];
const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/** The SQL type a parameter binds as: numbers by their default's shape, dates as DATE, strings untyped. */
export function parameterType(p: Pick<QaParameter, "type" | "default">): string | null {
  if (p.type === "date") return "DATE";
  if (p.type === "number") return /^\s*[+-]?\d+\s*$/.test(p.default ?? "") ? "BIGINT" : "DOUBLE";
  return null;
}

/** The statement for an answer's SQL with its parameters bound to their defaults. */
export function sqlRequest(sql: string, parameters: readonly Pick<QaParameter, "name" | "type" | "default">[] = []): SqlRequest {
  return {
    statement: sql.replace(/[\s;]+$/u, ""),
    parameters: parameters.map((p) => {
      const type = parameterType(p);
      const value = p.default ?? null;
      return type ? { name: p.name, value, type } : { name: p.name, value };
    }),
  };
}

function failed(statement: Statement): ApiError {
  const code = statement.error?.error_code ?? "INTERNAL_ERROR";
  const http = contract.errors.find((e) => e.code === code)?.http ?? 500;
  return new ApiError(http, { error_code: code, message: statement.error?.message ?? code });
}

/** Runs one statement to its end as the caller and returns its rows (or throws ApiError). */
export async function runQaSql(workspace: string, warehouseId: string, request: SqlRequest, rowLimit: number, signal?: AbortSignal): Promise<QueryResult> {
  let statement = await executeStatement(workspace, { ...request, warehouse_id: warehouseId, row_limit: rowLimit, wait_seconds: SUBMIT_WAIT_SECONDS });
  for (let attempt = 0; !isFinished(statement.status); attempt += 1) {
    await sleep(POLL_DELAYS_MS[Math.min(attempt, POLL_DELAYS_MS.length - 1)]!);
    if (signal?.aborted) throw new DOMException("aborted", "AbortError");
    statement = await getStatement(workspace, statement.statement_id);
  }
  if (statement.status === "failed") throw failed(statement);
  if (statement.status === "cancelled") throw new ApiError(400, { error_code: "INVALID_PARAMETER_VALUE", message: "The statement was cancelled." });
  return {
    columns: statement.columns ?? [],
    rows: statement.rows ?? [],
    row_count: statement.row_count ?? statement.rows?.length ?? 0,
    truncated: statement.truncated ?? false,
  };
}

/**
 * A failed run as a cue (web_app.access_cues): PERMISSION_DENIED names the
 * grants the asker needs; other errors keep the server's sanitized message.
 */
export function resultErrorCue(error: unknown): { title: string; detail: string; denied: boolean } {
  if (isApiError(error) && error.code === "PERMISSION_DENIED") {
    const named = error.detail && error.detail !== "PERMISSION_DENIED" ? ` ${error.detail}` : "";
    return {
      title: "You cannot read this data",
      detail: `Answers run as you: they need CAN_USE on the space's warehouse and USE CATALOG, USE SCHEMA and SELECT on every table they read.${named}`,
      denied: true,
    };
  }
  return { ...describeError(error), denied: false };
}

/** A failed run as one line, for a benchmark's fail reason. */
export function errorLine(error: unknown): string {
  const cue = resultErrorCue(error);
  return cue.detail && cue.detail !== cue.title ? `${cue.title}: ${cue.detail}` : cue.title;
}

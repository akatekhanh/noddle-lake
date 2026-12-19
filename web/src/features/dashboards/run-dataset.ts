"use client";

import { useQuery } from "@tanstack/react-query";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { contract } from "@/generated/contract";
import { executeStatement, getStatement, isFinished, type Statement } from "@/lib/api/endpoints/warehouse";
import { ApiError, isApiError } from "@/lib/api/errors";
import type { QueryResult } from "@/lib/gateway/run-query";
import { requestKey, type DatasetRequest } from "./statement";

// Dataset queries (data_paths.dashboard_query): the browser runs each
// dataset on the dashboard's SQL warehouse through the query gateway with
// the viewer's data token - executeStatement, then getStatement until it
// finishes - so rows never pass through the control plane. Results are
// cached per dashboard, version, dataset and request (statement plus bound
// parameter values) by react-query.

export const ROW_LIMIT = 10000;
const SUBMIT_WAIT_SECONDS = 5;
const POLL_DELAYS_MS = [250, 500, 1000];

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

function failed(statement: Statement): ApiError {
  const code = statement.error?.error_code ?? "INTERNAL_ERROR";
  const http = contract.errors.find((e) => e.code === code)?.http ?? 500;
  return new ApiError(http, { error_code: code, message: statement.error?.message ?? code });
}

/** Runs one statement to its end and returns its rows (or throws ApiError). */
export async function runStatement(workspace: string, warehouseId: string, request: DatasetRequest, signal?: AbortSignal): Promise<QueryResult> {
  let statement = await executeStatement(workspace, { ...request, warehouse_id: warehouseId, row_limit: ROW_LIMIT, wait_seconds: SUBMIT_WAIT_SECONDS });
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

export type DatasetQuery = {
  dashboardId: string;
  /** published or draft: the same dataset name may differ between them. */
  version: "published" | "draft";
  dataset: string;
  warehouseId: string | null | undefined;
  request: DatasetRequest | null;
  enabled?: boolean;
};

export const datasetKey = (ws: string, q: Pick<DatasetQuery, "dashboardId" | "version" | "dataset">, request: DatasetRequest | null) =>
  ["dashboards", ws, q.dashboardId, q.version, q.dataset, request ? requestKey(request) : null] as const;

/** One dataset's rows under the current filter values; cached 5 minutes. */
export function useDatasetResult(q: DatasetQuery) {
  const { workspace } = useWorkspaceRoute();
  return useQuery({
    queryKey: datasetKey(workspace.name, q, q.request),
    queryFn: ({ signal }) => runStatement(workspace.name, q.warehouseId!, q.request!, signal),
    enabled: (q.enabled ?? true) && Boolean(q.warehouseId) && q.request !== null,
    staleTime: 5 * 60_000,
    placeholderData: (previous) => previous,
    retry: false,
  });
}

/**
 * A dataset failure as a cue naming what is missing, never the raw engine
 * text (web_app.access_cues): PERMISSION_DENIED names the grant the viewer
 * needs; other errors keep the server's own sanitized message.
 */
export function datasetErrorCue(error: unknown): { title: string; detail: string } {
  if (isApiError(error) && error.code === "PERMISSION_DENIED") {
    const named = error.detail && !/^PERMISSION_DENIED$/.test(error.detail) ? ` ${error.detail}` : "";
    return {
      title: "You cannot read this data",
      detail: `Dataset queries run as you: they need CAN_USE on the warehouse and USE CATALOG, USE SCHEMA and SELECT on every table they read.${named}`,
    };
  }
  if (isApiError(error)) return { title: error.title, detail: error.detail || error.title };
  if (error instanceof Error && "title" in error && typeof error.title === "string") return { title: error.title, detail: error.message };
  return { title: "Query failed", detail: "The dataset could not be run. Try again." };
}

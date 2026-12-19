"use client";

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { listJobPoolComputes } from "@/lib/api/endpoints/workflows";
import {
  createEvaluationDataset,
  createEvaluationRun,
  deleteEvaluationDataset,
  getEvaluationRun,
  listEvaluationDatasets,
  listEvaluationRuns,
  type CreateEvaluationDataset,
  type CreateEvaluationRun,
  type EvaluationExample,
  type EvaluationRun,
} from "@/lib/api/endpoints/ai-agents";
import { pollWhile } from "@/lib/api/polling";
import { refreshAfterWrite } from "@/lib/api/query-client";
import { appendEvaluationRows } from "@/lib/gateway/ai-agents";

// Query keys and hooks of the Evaluation area. Runs poll while one is
// pending or running; their per-scorer counts arrive when the job succeeds.

export const evalKeys = {
  datasets: (ws: string) => ["ai", ws, "eval", "datasets"] as const,
  runs: (ws: string) => ["ai", ws, "eval", "runs"] as const,
  runList: (ws: string, datasetId: string) => ["ai", ws, "eval", "runs", "list", datasetId] as const,
  run: (ws: string, id: string) => ["ai", ws, "eval", "runs", "one", id] as const,
  jobComputes: (ws: string) => ["ai", ws, "eval", "job-computes"] as const,
};

function useWs(): string {
  return useWorkspaceRoute().workspace.id;
}

export function isRunActive(run: EvaluationRun): boolean {
  return run.state === "pending" || run.state === "running";
}

export function useDatasets() {
  const ws = useWs();
  return useQuery({ queryKey: evalKeys.datasets(ws), queryFn: listEvaluationDatasets });
}

export function useCreateDataset() {
  const ws = useWs();
  const client = useQueryClient();
  return useMutation({ mutationFn: (body: CreateEvaluationDataset) => createEvaluationDataset(body), onSuccess: () => refreshAfterWrite(client, evalKeys.datasets(ws)) });
}

export function useDeleteDataset() {
  const ws = useWs();
  const client = useQueryClient();
  return useMutation({ mutationFn: deleteEvaluationDataset, onSuccess: () => refreshAfterWrite(client, evalKeys.datasets(ws)) });
}

/** Runs, newest first; "" = every dataset. */
export function useRuns(datasetId = "") {
  const ws = useWs();
  return useQuery({
    queryKey: evalKeys.runList(ws, datasetId),
    queryFn: () => listEvaluationRuns(datasetId || undefined),
    ...pollWhile<EvaluationRun[]>((data) => Boolean(data?.some(isRunActive))),
  });
}

export function useRun(id: string | null) {
  const ws = useWs();
  return useQuery({
    queryKey: evalKeys.run(ws, id ?? ""),
    queryFn: () => getEvaluationRun(id!),
    enabled: id !== null,
    ...pollWhile<EvaluationRun>((data) => Boolean(data && isRunActive(data))),
  });
}

export function useCreateRun() {
  const ws = useWs();
  const client = useQueryClient();
  return useMutation({ mutationFn: (body: CreateEvaluationRun) => createEvaluationRun(body), onSuccess: () => refreshAfterWrite(client, evalKeys.runs(ws)) });
}

/** Job computes the caller may use for a run (else the workspace default). */
export function useJobComputes() {
  const ws = useWs();
  return useQuery({ queryKey: evalKeys.jobComputes(ws), queryFn: listJobPoolComputes, staleTime: 60_000 });
}

/** Appends examples to a dataset's table through the AI gateway as the caller (MODIFY). */
export function useAppendRows() {
  const { workspace } = useWorkspaceRoute();
  return useMutation({ mutationFn: ({ table, rows }: { table: string; rows: EvaluationExample[] }) => appendEvaluationRows(workspace.name, table, rows) });
}

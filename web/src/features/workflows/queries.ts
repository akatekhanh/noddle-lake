import { useMutation, useQuery, useQueryClient, type QueryClient } from "@tanstack/react-query";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { listChangeFeeds, listSyncedTables } from "@/lib/api/endpoints/oltp";
import {
  cancelWorkflowRun,
  createWorkflow,
  deleteWorkflow,
  getWorkflow,
  getWorkflowPermissions,
  getWorkflowRun,
  listJobPoolComputes,
  listWorkflowRuns,
  listWorkflows,
  repairWorkflowRun,
  runWorkflow,
  setWorkflowPaused,
  updateWorkflow,
  updateWorkflowPermissions,
  type Workflow,
  type WorkflowRun,
  type WorkflowSettings,
  type WorkflowSummary,
} from "@/lib/api/endpoints/workflows";
import { pollWhile } from "@/lib/api/polling";
import type { PermissionsChange, PermissionsList } from "@/lib/api/types";
import { isRunActive } from "./model";

// Query keys and hooks of the workflows area, per workspace. Lists and runs
// poll every 2 s while a run is queued or running, never in a background tab.
export const workflowKeys = {
  all: (ws: string) => ["workflows", ws] as const,
  list: (ws: string) => ["workflows", ws, "list"] as const,
  detail: (ws: string, id: string) => ["workflows", ws, "workflow", id] as const,
  runs: (ws: string, id: string) => ["workflows", ws, "workflow", id, "runs"] as const,
  recent: (ws: string, id: string) => ["workflows", ws, "workflow", id, "runs", "recent"] as const,
  run: (ws: string, id: string, runId: string) => ["workflows", ws, "workflow", id, "run", runId] as const,
  acl: (ws: string, id: string) => ["workflows", ws, "workflow", id, "acl"] as const,
  computes: (ws: string) => ["workflows", ws, "computes"] as const,
  synced: (ws: string, instance: string) => ["workflows", ws, "synced", instance] as const,
  feeds: (ws: string, instance: string) => ["workflows", ws, "feeds", instance] as const,
};

function useWs(): string {
  return useWorkspaceRoute().workspace.id;
}

export function useWorkflows() {
  const ws = useWs();
  return useQuery({
    queryKey: workflowKeys.list(ws),
    queryFn: listWorkflows,
    ...pollWhile<WorkflowSummary[]>((data) => Boolean(data?.some((w) => isRunActive(w.last_run)))),
  });
}

export function useWorkflow(id: string) {
  const ws = useWs();
  return useQuery({ queryKey: workflowKeys.detail(ws, id), queryFn: () => getWorkflow(id), enabled: id !== "" });
}

export function useWorkflowRuns(id: string) {
  const ws = useWs();
  return useQuery({
    queryKey: workflowKeys.runs(ws, id),
    queryFn: () => listWorkflowRuns(id),
    ...pollWhile<WorkflowRun[]>((data) => Boolean(data?.some(isRunActive))),
  });
}

/** Number of runs in a workflow row's status strip. */
export const RECENT_RUNS = 10;

/**
 * The newest runs of one workflow for its row's status strip (the list API
 * returns only the last run). Fetched per visible row, cached 30 s; the
 * list's own polling refreshes it when the last run changes.
 */
export function useRecentWorkflowRuns(id: string, lastRunId: string | null) {
  const ws = useWs();
  return useQuery({
    queryKey: [...workflowKeys.recent(ws, id), lastRunId],
    queryFn: () => listWorkflowRuns(id, RECENT_RUNS),
    staleTime: 30_000,
    enabled: lastRunId !== null,
  });
}

export function useWorkflowRun(id: string, runId: string) {
  const ws = useWs();
  return useQuery({
    queryKey: workflowKeys.run(ws, id, runId),
    queryFn: () => getWorkflowRun(id, runId),
    ...pollWhile<WorkflowRun>(isRunActive),
  });
}

function refreshWorkflow(client: QueryClient, ws: string, id?: string) {
  void client.invalidateQueries({ queryKey: workflowKeys.list(ws) });
  if (id) void client.invalidateQueries({ queryKey: workflowKeys.detail(ws, id) });
}

function cacheWorkflow(client: QueryClient, ws: string, workflow: Workflow) {
  client.setQueryData(workflowKeys.detail(ws, workflow.id), workflow);
  void client.invalidateQueries({ queryKey: workflowKeys.list(ws) });
}

export function useSaveWorkflow(id: string | null) {
  const ws = useWs();
  const client = useQueryClient();
  return useMutation({
    mutationFn: (settings: WorkflowSettings) => (id ? updateWorkflow(id, settings) : createWorkflow(settings)),
    onSuccess: (workflow) => cacheWorkflow(client, ws, workflow),
  });
}

export function useDeleteWorkflow(id: string) {
  const ws = useWs();
  const client = useQueryClient();
  return useMutation({
    mutationFn: () => deleteWorkflow(id),
    onSuccess: () => {
      client.removeQueries({ queryKey: workflowKeys.detail(ws, id) });
      void client.invalidateQueries({ queryKey: workflowKeys.list(ws) });
    },
  });
}

export function useSetPaused() {
  const ws = useWs();
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ id, paused }: { id: string; paused: boolean }) => setWorkflowPaused(id, paused),
    onSuccess: (workflow) => cacheWorkflow(client, ws, workflow),
  });
}

function cacheRun(client: QueryClient, ws: string, run: WorkflowRun) {
  client.setQueryData(workflowKeys.run(ws, run.workflow_id, run.run_id), run);
  void client.invalidateQueries({ queryKey: workflowKeys.runs(ws, run.workflow_id) });
  refreshWorkflow(client, ws);
}

export function useRunWorkflow() {
  const ws = useWs();
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ id, parameters }: { id: string; parameters?: Record<string, string> }) => runWorkflow(id, parameters),
    onSuccess: (run) => cacheRun(client, ws, run),
  });
}

export function useCancelWorkflowRun(id: string, runId: string) {
  const ws = useWs();
  const client = useQueryClient();
  return useMutation({ mutationFn: () => cancelWorkflowRun(id, runId), onSuccess: (run) => cacheRun(client, ws, run) });
}

export function useRepairWorkflowRun(id: string, runId: string) {
  const ws = useWs();
  const client = useQueryClient();
  return useMutation({ mutationFn: (tasks: string[]) => repairWorkflowRun(id, runId, tasks), onSuccess: (run) => cacheRun(client, ws, run) });
}

/** The workflow ACL and a writer for the shared ACL panel. */
export function useWorkflowAcl(id: string, enabled: boolean) {
  const ws = useWs();
  const client = useQueryClient();
  const acl = useQuery({ queryKey: workflowKeys.acl(ws, id), queryFn: () => getWorkflowPermissions(id), enabled });
  const writer = {
    update: (changes: PermissionsChange[]) => updateWorkflowPermissions(id, changes),
    onUpdated: (data: PermissionsList) => {
      client.setQueryData(workflowKeys.acl(ws, id), data);
      refreshWorkflow(client, ws, id);
    },
  };
  return { acl, writer };
}

export function useJobPoolComputes() {
  const ws = useWs();
  return useQuery({ queryKey: workflowKeys.computes(ws), queryFn: listJobPoolComputes });
}

export function useInstanceSyncedTables(instance: string) {
  const ws = useWs();
  return useQuery({ queryKey: workflowKeys.synced(ws, instance), queryFn: () => listSyncedTables(instance), enabled: instance !== "" });
}

export function useInstanceChangeFeeds(instance: string) {
  const ws = useWs();
  return useQuery({ queryKey: workflowKeys.feeds(ws, instance), queryFn: () => listChangeFeeds(instance), enabled: instance !== "" });
}

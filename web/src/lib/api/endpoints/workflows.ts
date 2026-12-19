import { fetchAllPages, http, unwrap } from "../client";
import type { components } from "../schema";
import type { PermissionsChange, PermissionsList } from "../types";

// Workflows of the calling workspace (business-spec workflows, openapi
// "Phase 7 - workflows", planned): definitions, their runs and task runs.
// Every task run is a job (the Jobs area shows it by job_id).

type Schemas = components["schemas"];

export type WorkflowTask = Schemas["WorkflowTask"];
export type WorkflowTaskKind = WorkflowTask["kind"];
export type WorkflowRunIf = NonNullable<WorkflowTask["run_if"]>;
export type WorkflowTrigger = Schemas["WorkflowTrigger"];
export type WorkflowTriggerKind = WorkflowTrigger["kind"];
export type WorkflowParameter = Schemas["WorkflowParameter"];
export type WorkflowParameterType = WorkflowParameter["type"];
export type WorkflowSettings = Schemas["WorkflowSettings"];
export type WorkflowRun = Schemas["WorkflowRun"];
export type WorkflowRunState = WorkflowRun["state"];
export type TaskRun = Schemas["TaskRun"];
export type Compute = Schemas["Compute"];

/** The workflow ACL ladder (business-spec workspace_objects workflow). */
export type WorkflowLevel = NonNullable<Schemas["Workflow"]["caller_level"]>;

export type Workflow = Schemas["Workflow"];
export type WorkflowSummary = Schemas["WorkflowSummary"];

export function listWorkflows(): Promise<WorkflowSummary[]> {
  return fetchAllPages(async (page_token) => {
    const data = unwrap(await http().GET("/1.0/lake/workflows", { params: { query: { page_token } } }));
    return { items: data.workflows, next: data.next_page_token ?? undefined };
  });
}

export async function createWorkflow(body: WorkflowSettings): Promise<Workflow> {
  return unwrap(await http().POST("/1.0/lake/workflows", { body }));
}

export async function getWorkflow(id: string): Promise<Workflow> {
  return unwrap(await http().GET("/1.0/lake/workflows/{id}", { params: { path: { id } } }));
}

export async function updateWorkflow(id: string, body: WorkflowSettings): Promise<Workflow> {
  return unwrap(await http().PUT("/1.0/lake/workflows/{id}", { params: { path: { id } }, body }));
}

export async function deleteWorkflow(id: string): Promise<void> {
  unwrap(await http().DELETE("/1.0/lake/workflows/{id}", { params: { path: { id } } }));
}

export async function setWorkflowPaused(id: string, paused: boolean): Promise<Workflow> {
  return unwrap(await http().POST("/1.0/lake/workflows/{id}/pause", { params: { path: { id } }, body: { paused } }));
}

/** The newest page of runs (newest first); the matrix shows only recent runs. */
export async function listWorkflowRuns(id: string, maxResults?: number): Promise<WorkflowRun[]> {
  const query = maxResults ? { max_results: maxResults } : undefined;
  return unwrap(await http().GET("/1.0/lake/workflows/{id}/runs", { params: { path: { id }, query } })).runs;
}

export async function runWorkflow(id: string, parameters?: Record<string, string>): Promise<WorkflowRun> {
  return unwrap(await http().POST("/1.0/lake/workflows/{id}/runs", { params: { path: { id } }, body: parameters ? { parameters } : {} }));
}

export async function getWorkflowRun(id: string, runId: string): Promise<WorkflowRun> {
  return unwrap(await http().GET("/1.0/lake/workflows/{id}/runs/{run_id}", { params: { path: { id, run_id: runId } } }));
}

export async function cancelWorkflowRun(id: string, runId: string): Promise<WorkflowRun> {
  return unwrap(await http().POST("/1.0/lake/workflows/{id}/runs/{run_id}/cancel", { params: { path: { id, run_id: runId } } }));
}

/** Re-runs `tasks` (default: every failed or cancelled task) and everything downstream. */
export async function repairWorkflowRun(id: string, runId: string, tasks?: string[]): Promise<WorkflowRun> {
  return unwrap(
    await http().POST("/1.0/lake/workflows/{id}/runs/{run_id}/repair", {
      params: { path: { id, run_id: runId } },
      body: tasks ? { tasks } : {},
    }),
  );
}

/** Job-pool computes the caller may use; tasks name one (null = the workspace default). */
export async function listJobPoolComputes(): Promise<Compute[]> {
  return unwrap(await http().GET("/1.0/lake/computes", { params: { query: { kind: "job_pool" } } })).computes;
}

export async function getWorkflowPermissions(id: string): Promise<PermissionsList> {
  return unwrap(await http().GET("/1.0/lake/workflows/{id}/permissions", { params: { path: { id } } }));
}

export async function updateWorkflowPermissions(id: string, changes: PermissionsChange[]): Promise<PermissionsList> {
  return unwrap(await http().PATCH("/1.0/lake/workflows/{id}/permissions", { params: { path: { id } }, body: { changes } }));
}

import { http, unwrap } from "../client";
import type { paths } from "../schema";
import type { Job, JobKind, JobStatus, PermissionsChange, PermissionsList } from "../types";

// Jobs of the calling workspace: listJobs pages them newest first (only those
// the caller has CAN_VIEW on; a workspace admin holds CAN_MANAGE on all).

export type SubmitJob = { kind: JobKind; max_attempts?: number; payload?: Record<string, unknown> };

// The contract types payload as a bare `type: object`, which openapi-typescript
// renders as an object that admits no keys; the kind decides its shape.
type SubmitJobBody = paths["/1.0/lake/jobs"]["post"]["requestBody"]["content"]["application/json"];

export async function submitJob(body: SubmitJob): Promise<Job> {
  return unwrap(await http().POST("/1.0/lake/jobs", { body: body as unknown as SubmitJobBody }));
}

export type JobsPage = { jobs: Job[]; next?: string };

/** One page of listJobs; a page may be empty while `next` is set (AC-LIST-01). */
export async function listJobs(query: { state?: JobStatus | null; pageToken?: string | null; maxResults?: number }): Promise<JobsPage> {
  const data = unwrap(
    await http().GET("/1.0/lake/jobs", {
      params: { query: { state: query.state ?? undefined, page_token: query.pageToken ?? undefined, max_results: query.maxResults } },
    }),
  );
  return { jobs: data.jobs, next: data.next_page_token || undefined };
}

export async function getJob(id: string): Promise<Job> {
  return unwrap(await http().GET("/1.0/lake/jobs/{id}", { params: { path: { id } } }));
}

export async function cancelJob(id: string): Promise<Job> {
  return unwrap(await http().POST("/1.0/lake/jobs/{id}/cancel", { params: { path: { id } } }));
}

export async function getJobPermissions(id: string): Promise<PermissionsList> {
  return unwrap(await http().GET("/1.0/lake/jobs/{id}/permissions", { params: { path: { id } } }));
}

export async function updateJobPermissions(id: string, changes: PermissionsChange[]): Promise<PermissionsList> {
  return unwrap(await http().PATCH("/1.0/lake/jobs/{id}/permissions", { params: { path: { id } }, body: { changes } }));
}

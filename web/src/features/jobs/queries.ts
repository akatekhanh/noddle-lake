import { keepPreviousData, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { cancelJob, getJob, getJobPermissions, listJobs, submitJob, updateJobPermissions, type JobsPage } from "@/lib/api/endpoints/jobs";
import { pollWhile } from "@/lib/api/polling";
import type { Job, JobStatus, PermissionsChange, PermissionsList } from "@/lib/api/types";
import { isActive } from "./job-format";

// Query keys and hooks of the jobs area. A page of runs polls every 2 s while
// any of its runs is pending or running, never in a background tab, and
// stops once all are terminal.
export const jobKeys = {
  all: (ws: string) => ["jobs", ws] as const,
  runs: (ws: string, state: JobStatus | null, pageToken: string | null) => ["jobs", ws, "runs", state, pageToken] as const,
  detail: (ws: string, id: string) => ["jobs", ws, "job", id] as const,
  acl: (ws: string, id: string) => ["jobs", ws, "job", id, "acl"] as const,
};

/** Rows per listJobs page: the table's smallest page, so it never pages again. */
export const RUNS_PAGE_SIZE = 25;

/** One listJobs page of the workspace's runs the caller may view, newest first. */
export function useRuns(state: JobStatus | null, pageToken: string | null) {
  const { workspace } = useWorkspaceRoute();
  const client = useQueryClient();
  return useQuery({
    queryKey: jobKeys.runs(workspace.id, state, pageToken),
    queryFn: async () => {
      const page = await listJobs({ state, pageToken, maxResults: RUNS_PAGE_SIZE });
      for (const job of page.jobs) client.setQueryData(jobKeys.detail(workspace.id, job.id), job);
      return page;
    },
    placeholderData: keepPreviousData,
    ...pollWhile<JobsPage>((data) => Boolean(data?.jobs.some(isActive))),
  });
}

export function useJob(id: string | null) {
  const { workspace } = useWorkspaceRoute();
  return useQuery({
    queryKey: jobKeys.detail(workspace.id, id ?? ""),
    queryFn: () => getJob(id!),
    enabled: id !== null,
    ...pollWhile<Job>(isActive),
  });
}

function refreshRuns(client: ReturnType<typeof useQueryClient>, ws: string) {
  return client.invalidateQueries({ queryKey: [...jobKeys.all(ws), "runs"] });
}

export function useSubmitSqlJob() {
  const { workspace } = useWorkspaceRoute();
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ catalog, sql }: { catalog: string; sql: string }) => submitJob({ kind: "sql", payload: { catalog, sql } }),
    onSuccess: (job) => {
      client.setQueryData(jobKeys.detail(workspace.id, job.id), job);
      void refreshRuns(client, workspace.id);
    },
  });
}

export function useCancelJob(id: string) {
  const { workspace } = useWorkspaceRoute();
  const client = useQueryClient();
  return useMutation({
    mutationFn: () => cancelJob(id),
    onSuccess: (job) => {
      client.setQueryData(jobKeys.detail(workspace.id, id), job);
      void refreshRuns(client, workspace.id);
    },
  });
}

export function useJobAcl(id: string, enabled = true) {
  const { workspace } = useWorkspaceRoute();
  return useQuery({ queryKey: jobKeys.acl(workspace.id, id), queryFn: () => getJobPermissions(id), enabled });
}

/** Writer for the shared ACL panel: updateJobPermissions, then cache the new ACL. */
export function useJobAclWriter(id: string) {
  const { workspace } = useWorkspaceRoute();
  const client = useQueryClient();
  return {
    update: (changes: PermissionsChange[]) => updateJobPermissions(id, changes),
    onUpdated: (data: PermissionsList) => client.setQueryData(jobKeys.acl(workspace.id, id), data),
  };
}

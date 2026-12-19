import type { Job, JobKind, JobStatus } from "@/lib/api/types";

// Display helpers for jobs. States map to the kit's canonical status
// vocabulary (StatusPill), so a job state looks the same everywhere.
const KIND_LABELS: Record<JobKind, string> = {
  ingest: "Ingest",
  transform: "Transform",
  quality_scan: "Quality scan",
  sync: "Sync",
  export: "Export",
  sql: "SQL",
  serve_copy: "Mart copy",
  sync_table: "Synced table",
  change_feed: "Change feed",
  oltp_provision: "Database provisioning",
  system_export: "System table export",
  vector_sync: "Vector index sync",
  stream_ingest: "Stream ingest",
  workspace_purge: "Workspace purge",
  evaluation: "Evaluation run",
};

export const JOB_STATES: JobStatus[] = ["pending", "running", "succeeded", "failed", "cancelled"];

export function kindLabel(kind: JobKind): string {
  return KIND_LABELS[kind] ?? kind;
}

export function shortId(id: string): string {
  return id.slice(0, 8);
}

/** pending or running: the job can still change (and be cancelled). */
export function isActive(job: Pick<Job, "status"> | undefined): boolean {
  return job?.status === "pending" || job?.status === "running";
}

/** Time from submission to finish, or to now while the job is active. */
export function jobDuration(job: Job, now: number): number | null {
  if (job.finished_at) return job.finished_at - job.created_at;
  return isActive(job) ? now - job.created_at : null;
}

export function firstLine(text: string, max = 90): string {
  const line = text.trim().split("\n")[0] ?? "";
  return line.length > max ? `${line.slice(0, max - 1)}…` : line;
}

type Level = NonNullable<Job["caller_level"]>;
const LADDER: Level[] = ["CAN_VIEW", "CAN_MANAGE_RUN", "CAN_MANAGE", "IS_OWNER"];

/**
 * Whether the caller's level on the job (caller_level, from the API) is at
 * least `wanted`. Decides only which actions show; the server checks the call.
 */
export function holdsAtLeast(job: Pick<Job, "caller_level">, wanted: Level): boolean {
  return job.caller_level != null && LADDER.indexOf(job.caller_level) >= LADDER.indexOf(wanted);
}

/** One line on what the run does, from its payload (null when nothing to say). */
export function runSummary(job: Pick<Job, "kind" | "payload">): string | null {
  const { sql, target_table: target, source_table: source } = job.payload;
  if (sql) return firstLine(sql);
  if (job.kind === "system_export" && job.payload.system_table) return `${job.payload.catalog ?? "system"}.${job.payload.system_table}`;
  if (job.kind === "serve_copy" && target) return source ? `${source} -> mart ${target}` : `mart ${target}`;
  if (target && source) return `${source} -> ${target}`;
  return null;
}

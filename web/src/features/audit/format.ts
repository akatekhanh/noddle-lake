import type { AuditEvent } from "@/lib/api/types";

/** Event time to the second, in the viewer's locale. */
export function formatEventTime(ms: number): string {
  return new Date(ms).toLocaleString(undefined, {
    year: "numeric",
    month: "short",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
  });
}

/** The caller as shown: null means the call failed authentication. */
export function principalLabel(event: AuditEvent): string {
  return event.principal ?? "unauthenticated";
}

/** Flags under the principal: internal job workers, and the job they act for. */
export function principalFlags(event: AuditEvent): string[] {
  return [...(event.internal ? ["internal"] : []), ...(event.job_id ? ["job"] : [])];
}

/** request_params as indented JSON, or null when the operation keeps no body. */
export function formatParams(params: AuditEvent["request_params"]): string | null {
  if (params === null || params === undefined) return null;
  return JSON.stringify(params, null, 2);
}

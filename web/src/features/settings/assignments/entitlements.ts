import { contract } from "@/generated/contract";
import type { AssignmentEntitlement, WorkspaceAssignment } from "@/lib/api/types";

// business-spec entitlements: what an assignment allows in this workspace.
// WORKSPACE_ADMIN rides the same list in the API and implies every entitlement.
export const ADMIN: AssignmentEntitlement = "WORKSPACE_ADMIN";

export const ENTITLEMENTS = contract.entitlements.map((e) => ({ name: e.name as AssignmentEntitlement, allows: e.allows }));

/** Column headers, short enough for one table row per principal. */
export const SHORT_LABEL: Record<string, string> = {
  WORKSPACE_ACCESS: "Workspace",
  SQL_ACCESS: "SQL",
  CONSUMER_ACCESS: "Consumer",
  ALLOW_COMPUTE_CREATE: "Create compute",
  WORKSPACE_ADMIN: "Admin",
};

/** One of these is needed to use the workspace at all (entitlements.rules). */
export const ACCESS = new Set<string>(["WORKSPACE_ACCESS", "SQL_ACCESS", "CONSUMER_ACCESS"]);

/** A new assignment's entitlements unless the admin picks others (entitlements.rules). */
export const DEFAULT_ENTITLEMENTS: AssignmentEntitlement[] = ["WORKSPACE_ACCESS", "SQL_ACCESS"];

export function toggled(direct: readonly string[], name: AssignmentEntitlement, on: boolean): AssignmentEntitlement[] {
  const set = new Set(direct as AssignmentEntitlement[]);
  if (on) set.add(name);
  else set.delete(name);
  return [...set];
}

export function isAdmin(row: WorkspaceAssignment): boolean {
  return row.entitlements.includes(ADMIN) || (row.effective_entitlements ?? []).includes(ADMIN);
}

/** Effective entitlements (direct plus group-inherited); admins hold every one. */
export function effectiveOf(row: WorkspaceAssignment): Set<string> {
  if (isAdmin(row)) return new Set([...ENTITLEMENTS.map((e) => e.name), ADMIN]);
  return new Set([...row.entitlements, ...(row.effective_entitlements ?? [])]);
}

/** Whether the principal can use the workspace at all. */
export function canEnter(row: WorkspaceAssignment): boolean {
  return [...effectiveOf(row)].some((e) => ACCESS.has(e) || e === ADMIN);
}

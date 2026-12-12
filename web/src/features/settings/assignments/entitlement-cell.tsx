"use client";

import type { AssignmentEntitlement, WorkspaceAssignment } from "@/lib/api/types";
import { ADMIN, effectiveOf, isAdmin } from "./entitlements";

type Props = {
  row: WorkspaceAssignment;
  name: AssignmentEntitlement;
  editable: boolean;
  pending: boolean;
  onToggle: (on: boolean) => void;
};

/**
 * One entitlement of one principal: the checkbox is the direct entitlement;
 * a held-but-not-direct one is marked "inherited" (through a group, or
 * because WORKSPACE_ADMIN holds every entitlement).
 */
export function EntitlementCell({ row, name, editable, pending, onToggle }: Props) {
  const direct = row.entitlements.includes(name);
  const effective = effectiveOf(row).has(name);
  const viaAdmin = name !== ADMIN && isAdmin(row) && !direct;
  const inherited = effective && !direct;
  return (
    <span className="inline-flex flex-col items-start gap-0.5">
      <input
        type="checkbox"
        className="accent-accent"
        aria-label={`${name} for ${row.principal}`}
        checked={direct}
        disabled={!editable || pending || viaAdmin}
        onChange={(event) => onToggle(event.target.checked)}
      />
      {inherited ? <span className="text-[11px] leading-none text-muted">{viaAdmin ? "as admin" : "inherited"}</span> : null}
    </span>
  );
}

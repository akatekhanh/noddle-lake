import { StatusPill } from "@/components/kit";
import type { AccountStatus } from "@/lib/api/types";

// Account lifecycle (phase 11 draft: trial, active, suspended, closing,
// deleted). The generated type still has active and suspended only, until
// the architect merges .local/tasks/pl1-openapi-draft.yaml.
export type LifecycleStatus = AccountStatus | "trial" | "closing" | "deleted";

const PILL: Record<LifecycleStatus, { status: string; label: string }> = {
  trial: { status: "ready", label: "Trial" },
  active: { status: "active", label: "Active" },
  suspended: { status: "suspended", label: "Suspended" },
  closing: { status: "pending", label: "Closing" },
  deleted: { status: "cancelled", label: "Deleted" },
};

/** Account status by icon and label (active: ready mark, suspended: ban mark, closing: clock). */
export function AccountStatusPill({ status, size }: { status: LifecycleStatus; size?: "sm" | "md" }) {
  const pill = PILL[status] ?? { status, label: status };
  return <StatusPill status={pill.status} label={pill.label} size={size} />;
}

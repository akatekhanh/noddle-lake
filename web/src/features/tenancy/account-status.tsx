import { StatusPill } from "@/components/kit";
import type { AccountStatus } from "@/lib/api/types";

const LABEL: Record<AccountStatus, string> = { active: "Active", suspended: "Suspended" };

/** Account status by icon and label (active: ready mark, suspended: ban mark). */
export function AccountStatusPill({ status, size }: { status: AccountStatus; size?: "sm" | "md" }) {
  return <StatusPill status={status} label={LABEL[status]} size={size} />;
}

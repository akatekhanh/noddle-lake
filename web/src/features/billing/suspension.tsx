"use client";

import { Lock } from "lucide-react";
import Link from "next/link";
import { EmptyState } from "@/components/kit";
import type { AccountBilling, SuspendReason } from "@/lib/api/endpoints/billing-ledger";
import { isApiError } from "@/lib/api/errors";
import { useAccountBilling } from "./ledger/queries";

// An account suspended for billing or at trial end (business-spec tenancy
// rules, AC-TEN-03): its account admins keep the Billing area - plan,
// payment method, invoices and credits - and nothing else. The server
// refuses every other call; the console shows the suspension instead of
// sending them.

export const BILLING_HREF = "/account/billing";

const REASON: Record<SuspendReason, string> = {
  billing: "An invoice is more than 30 days overdue. Paying it reinstates the account.",
  trial_ended: "The trial has ended. Picking a plan reinstates the account.",
};

/** The billing reason the account is suspended for, or null when it is not suspended by billing. */
export function suspendedFor(b: AccountBilling | undefined): SuspendReason | null {
  if (!b || b.account.status !== "suspended") return null;
  return b.profile.suspended_for;
}

/** The calling account's billing suspension (ACCOUNT_ADMIN only: pass `enabled` false for anyone else). */
export function useBillingSuspension(enabled: boolean) {
  const billing = useAccountBilling({ enabled });
  return { reason: suspendedFor(billing.data), pending: enabled && billing.isPending && !billing.isError };
}

/** Whether a refused call says the account is suspended (every call but billing's, while suspended). */
export function isSuspensionError(error: unknown): boolean {
  return isApiError(error) && error.code === "PERMISSION_DENIED" && / is suspended\b/.test(error.detail);
}

/** The banner above every page of a suspended account's console. */
export function SuspensionBanner({ reason }: { reason: SuspendReason }) {
  return (
    <div className="px-4 pt-3 sm:px-6">
      <div role="alert" className="flex items-start gap-2 rounded-md border border-destructive/40 bg-destructive/5 px-3 py-2">
        <Lock aria-hidden className="mt-0.5 size-4 shrink-0 text-destructive" />
        <div className="min-w-0 flex-1">
          <p className="text-[13px] font-medium text-ink">This account is suspended</p>
          <p className="text-xs break-words text-muted">
            {REASON[reason]} Until then only Billing is available; data, workspaces and jobs are kept as they are.
          </p>
        </div>
        <Link href={BILLING_HREF} className="shrink-0 text-[13px] font-medium text-ink underline underline-offset-4">
          Go to Billing
        </Link>
      </div>
    </div>
  );
}

/** What an area other than Billing shows while the account is suspended. */
export function SuspendedArea({ reason }: { reason: SuspendReason | null }) {
  return (
    <EmptyState
      kind="no-permission"
      title="Unavailable while the account is suspended"
      description={reason ? REASON[reason] : "Nothing in it can be used until it is reactivated; its data is kept. Ask an account admin."}
      action={
        reason ? (
          <Link href={BILLING_HREF} className="text-[13px] font-medium text-ink underline underline-offset-4">
            Go to Billing
          </Link>
        ) : undefined
      }
    />
  );
}

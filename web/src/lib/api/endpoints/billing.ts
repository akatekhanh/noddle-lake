import { accountLevel, http, unwrap } from "../client";
import type { AccountClosure, Notice, SupportAccess, UsageSummary } from "../types";
import { usageParams, type UsageQuery } from "./platform-ops";

// Account console calls of phase 11 (ACCOUNT_ADMIN, account-level): the
// account's usage, support-access approvals and closure. listActiveNotices
// is for any signed-in caller (account and workspace consoles).

export async function getAccountUsage(q: UsageQuery): Promise<UsageSummary> {
  const query = usageParams({ ...q, account_id: null });
  return unwrap(await http().GET("/1.0/lake/account/usage", { params: { query }, ...accountLevel }));
}

export async function listAccountSupportAccess(): Promise<SupportAccess[]> {
  return unwrap(await http().GET("/1.0/lake/account/support-access", accountLevel)).requests;
}

export type SupportDecision = "approve" | "deny" | "revoke";

export async function decideSupportAccess(id: string, decision: SupportDecision): Promise<SupportAccess> {
  const init = { params: { path: { id } }, ...accountLevel };
  switch (decision) {
    case "approve":
      return unwrap(await http().POST("/1.0/lake/account/support-access/{id}/approve", init));
    case "deny":
      return unwrap(await http().POST("/1.0/lake/account/support-access/{id}/deny", init));
    default:
      return unwrap(await http().POST("/1.0/lake/account/support-access/{id}/revoke", init));
  }
}

export async function getAccountClosure(): Promise<AccountClosure | null> {
  return unwrap(await http().GET("/1.0/lake/account/closure", accountLevel)).closure ?? null;
}

export async function requestAccountClosure(reason: string): Promise<AccountClosure> {
  return unwrap(await http().POST("/1.0/lake/account/closure", { body: { reason }, ...accountLevel }));
}

export async function withdrawAccountClosure(): Promise<AccountClosure> {
  return unwrap(await http().POST("/1.0/lake/account/closure/withdraw", accountLevel));
}

/** Notices active now for the caller's account (account-level: notices are per account, not per workspace). */
export async function listActiveNotices(): Promise<Notice[]> {
  return unwrap(await http().GET("/1.0/lake/notices", accountLevel)).notices;
}

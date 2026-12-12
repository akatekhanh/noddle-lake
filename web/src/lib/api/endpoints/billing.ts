import { opsCall } from "./ops-call";
import { usageParams, type AccountClosure, type Notice, type SupportAccess, type UsageQuery, type UsageSummary } from "./platform-ops";

// Account console calls of phase 11 (ACCOUNT_ADMIN, account-level): the
// account's usage, support-access approvals and closure. listActiveNotices
// is for any signed-in caller (account and workspace consoles).

const A = "/1.0/lake/account";

export function getAccountUsage(q: UsageQuery): Promise<UsageSummary> {
  return opsCall("GET", `${A}/usage`, { query: usageParams({ ...q, account_id: null }), accountLevel: true });
}

export async function listAccountSupportAccess(): Promise<SupportAccess[]> {
  return (await opsCall<{ requests: SupportAccess[] }>("GET", `${A}/support-access`, { accountLevel: true })).requests;
}

export type SupportDecision = "approve" | "deny" | "revoke";

export function decideSupportAccess(id: string, decision: SupportDecision): Promise<SupportAccess> {
  return opsCall("POST", `${A}/support-access/${encodeURIComponent(id)}/${decision}`, { accountLevel: true });
}

export async function getAccountClosure(): Promise<AccountClosure | null> {
  return (await opsCall<{ closure: AccountClosure | null }>("GET", `${A}/closure`, { accountLevel: true })).closure;
}

export function requestAccountClosure(reason: string): Promise<AccountClosure> {
  return opsCall("POST", `${A}/closure`, { body: { reason }, accountLevel: true });
}

export function withdrawAccountClosure(): Promise<AccountClosure> {
  return opsCall("POST", `${A}/closure/withdraw`, { accountLevel: true });
}

/** Notices active now for the caller's account (account-level: notices are per account, not per workspace). */
export async function listActiveNotices(): Promise<Notice[]> {
  return (await opsCall<{ notices: Notice[] }>("GET", "/1.0/lake/notices", { accountLevel: true })).notices;
}

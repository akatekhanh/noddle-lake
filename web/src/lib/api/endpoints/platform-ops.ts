import type { Account } from "../types";
import { opsCall } from "./ops-call";

// Platform console calls of phase 11 (business-spec platform_operations):
// usage, staff and the platform audit log, support access, closures,
// notices and the fleet. Staff roles gate them on the server.

export type Meter =
  | "compute"
  | "sql_warehouse"
  | "serving"
  | "oltp"
  | "streaming_ingest"
  | "ai_tokens"
  | "serving_endpoint"
  | "vector_search"
  | "managed_storage"
  | "egress";

export type UsageRow = {
  day: number | null;
  account_id: string | null;
  workspace_id: string | null;
  meter: Meter;
  unit: string;
  product: string | null;
  compute_id: string | null;
  quantity: number;
  records: number;
};

export type UsageSummary = { start_time: number; end_time: number; rows: UsageRow[] };

export type UsageGroup = "day" | "account" | "workspace" | "meter" | "product" | "compute";

export type UsageQuery = {
  start_time?: number;
  end_time?: number;
  group_by: UsageGroup[];
  account_id?: string | null;
  workspace_id?: string | null;
  meter?: Meter | null;
};

export function usageParams(q: UsageQuery) {
  return {
    start_time: q.start_time,
    end_time: q.end_time,
    group_by: q.group_by.join(","),
    account_id: q.account_id,
    workspace_id: q.workspace_id,
    meter: q.meter,
  };
}

export type StaffRole = "PLATFORM_ADMIN" | "BILLING_ADMIN" | "SUPPORT" | "VIEWER";
export type StaffMember = { name: string; roles: StaffRole[] };
export type StaffAction = {
  id: string;
  at: number;
  actor: string;
  roles: string[];
  action: string;
  account_id: string | null;
  target: string | null;
  before: unknown;
  after: unknown;
};

export type SupportState = "pending" | "approved" | "denied" | "revoked" | "withdrawn" | "expired";
export type SupportAccess = {
  id: string;
  account_id: string;
  requested_by: string;
  reason: string;
  duration_hours: number;
  state: SupportState;
  requested_at: number;
  decided_by: string | null;
  decided_at: number | null;
  expires_at: number | null;
  revoked_by: string | null;
  revoked_at: number | null;
};

export type SupportView = {
  access: SupportAccess;
  account: Account;
  workspaces: { id: string; name: string; created_at: number }[];
  jobs: { id: string; workspace_id: string; kind: string; status: string; owner: string; attempt: number; created_at: number; finished_at: number | null }[];
};

export type ClosureState = "requested" | "confirmed" | "withdrawn" | "cancelled" | "deleted";
export type AccountClosure = {
  account_id: string;
  state: ClosureState;
  reason: string;
  requested_by: string;
  requested_at: number;
  confirmed_by: string | null;
  confirmed_at: number | null;
  export_ends_at: number | null;
  deleted_at: number | null;
  purge_state: string | null;
};

export type NoticeKind = "announcement" | "maintenance" | "incident";
export type Notice = {
  id: string;
  kind: NoticeKind;
  title: string;
  body: string;
  account_ids: string[];
  starts_at: number;
  ends_at: number | null;
  created_by: string;
  created_at: number;
  withdrawn_at: number | null;
  state: "scheduled" | "active" | "ended" | "withdrawn";
};
export type NoticeDraft = { kind: NoticeKind; title: string; body: string; account_ids: string[]; ends_at?: number | null };

export type Release = {
  id: string;
  version: string;
  channel: "stable" | "preview";
  ring: "created" | "canary" | "general";
  notes: string;
  created_by: string;
  created_at: number;
  updated_at: number;
};
export type MaintenanceWindow = { day: number | null; start_hour: number; hours: number };
export type FleetSettings = {
  account_id: string;
  release_channel: "stable" | "preview";
  ring: "canary" | "general";
  maintenance_window: MaintenanceWindow;
  updated_by: string;
  updated_at: number;
};
export type FeatureFlag = { account_id: string; flag: string; enabled: boolean; updated_by: string; updated_at: number };
export type FleetAgent = { identity: string; revoked: boolean; connected: boolean; version: string | null; last_seen_at: number | null; running_jobs: number | null };
export type FleetPlane = { id: string; name: string; kind: string; account_id: string | null; agents: FleetAgent[] };
export type FleetAccount = { account: Account; settings: FleetSettings; target_release: Release | null; in_window_now: boolean; feature_flags: FeatureFlag[] };
export type Fleet = { data_planes: FleetPlane[]; accounts: FleetAccount[]; releases: Release[] };

const P = "/1.0/platform";

export function getPlatformUsage(q: UsageQuery): Promise<UsageSummary> {
  return opsCall("GET", `${P}/usage`, { query: usageParams(q) });
}

export function runUsageRollup(): Promise<{ records: number }> {
  return opsCall("POST", `${P}/usage/rollup`);
}

export async function listStaff(): Promise<StaffMember[]> {
  return (await opsCall<{ staff: StaffMember[] }>("GET", `${P}/staff`)).staff;
}

export function listPlatformAudit(q: { account_id?: string | null; actor?: string | null; page_token?: string | null }): Promise<{ events: StaffAction[]; next_page_token: string | null }> {
  return opsCall("GET", `${P}/audit`, { query: { ...q, max_results: 50 } });
}

export async function listSupportAccess(accountId?: string | null): Promise<SupportAccess[]> {
  return (await opsCall<{ requests: SupportAccess[] }>("GET", `${P}/support-access`, { query: { account_id: accountId } })).requests;
}

export function requestSupportAccess(body: { account_id: string; reason: string; duration_hours: number }): Promise<SupportAccess> {
  return opsCall("POST", `${P}/support-access`, { body });
}

export function withdrawSupportAccess(id: string): Promise<SupportAccess> {
  return opsCall("POST", `${P}/support-access/${encodeURIComponent(id)}/withdraw`);
}

export function getSupportView(id: string): Promise<SupportView> {
  return opsCall("GET", `${P}/support-access/${encodeURIComponent(id)}/view`);
}

export async function listClosures(): Promise<AccountClosure[]> {
  return (await opsCall<{ closures: AccountClosure[] }>("GET", `${P}/closures`)).closures;
}

export function decideClosure(accountId: string, decision: "confirm" | "cancel"): Promise<AccountClosure> {
  return opsCall("POST", `${P}/accounts/${encodeURIComponent(accountId)}/closure/${decision}`);
}

export async function listNotices(): Promise<Notice[]> {
  return (await opsCall<{ notices: Notice[] }>("GET", `${P}/notices`)).notices;
}

export function publishNotice(body: NoticeDraft): Promise<Notice> {
  return opsCall("POST", `${P}/notices`, { body });
}

export function withdrawNotice(id: string): Promise<void> {
  return opsCall("DELETE", `${P}/notices/${encodeURIComponent(id)}`);
}

export function getFleet(): Promise<Fleet> {
  return opsCall("GET", `${P}/fleet`);
}

export function createRelease(body: { version: string; channel: string; notes: string }): Promise<Release> {
  return opsCall("POST", `${P}/releases`, { body });
}

export function promoteRelease(id: string, ring: "canary" | "general"): Promise<Release> {
  return opsCall("POST", `${P}/releases/${encodeURIComponent(id)}/promote`, { body: { ring } });
}

export function updateFleetSettings(
  accountId: string,
  body: { release_channel?: string; ring?: string; maintenance_window?: MaintenanceWindow },
): Promise<FleetSettings> {
  return opsCall("PATCH", `${P}/accounts/${encodeURIComponent(accountId)}/fleet-settings`, { body });
}

export function setFeatureFlag(accountId: string, flag: string, enabled: boolean): Promise<FeatureFlag> {
  return opsCall("PUT", `${P}/accounts/${encodeURIComponent(accountId)}/feature-flags/${encodeURIComponent(flag)}`, { body: { enabled } });
}

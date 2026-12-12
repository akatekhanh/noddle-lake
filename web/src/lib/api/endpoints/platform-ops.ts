import { http, unwrap } from "../client";
import type { paths } from "../schema";
import type { Fleet, FeatureFlag, FleetSettings, Meter, Notice, Release, StaffAction, StaffMember, SupportAccess, SupportAccountView, UsageSummary, AccountClosure } from "../types";

// Platform console calls of phase 11 (business-spec platform_operations):
// usage, staff and the platform audit log, support access, closures,
// notices and the fleet. Staff roles gate them on the server; the proxy
// sends every /api/1.0/platform/* call with the platform session's token.

export type {
  AccountClosure,
  ClosureState,
  FeatureFlag,
  Fleet,
  FleetAccount,
  FleetAgent,
  FleetPlane,
  FleetSettings,
  MaintenanceWindow,
  Meter,
  Notice,
  NoticeKind,
  Release,
  StaffAction,
  StaffMember,
  StaffRole,
  SupportAccess,
  SupportAccountView,
  SupportState,
  UsageRow,
  UsageSummary,
} from "../types";

/** How a usage summary is grouped; the meter is always a group. */
export type UsageGroup = "day" | "account" | "workspace" | "meter" | "product" | "compute";

export type UsageQuery = {
  start_time?: number;
  end_time?: number;
  group_by: UsageGroup[];
  account_id?: string | null;
  workspace_id?: string | null;
  meter?: Meter | null;
};

/** The query string of getPlatformUsage / getAccountUsage (empty values left out). */
export function usageParams(q: UsageQuery) {
  return {
    start_time: q.start_time,
    end_time: q.end_time,
    group_by: q.group_by.join(","),
    account_id: q.account_id || undefined,
    workspace_id: q.workspace_id || undefined,
    meter: q.meter || undefined,
  };
}

type Json<P extends keyof paths, M extends keyof paths[P]> = paths[P][M] extends { requestBody: { content: { "application/json": infer B } } } ? B : never;

export type NoticeDraft = Json<"/1.0/platform/notices", "post">;
export type FleetSettingsChange = Json<"/1.0/platform/accounts/{id}/fleet-settings", "patch">;
export type ReleaseDraft = Json<"/1.0/platform/releases", "post">;
export type SupportRequestDraft = Json<"/1.0/platform/support-access", "post">;

export async function getPlatformUsage(q: UsageQuery): Promise<UsageSummary> {
  return unwrap(await http().GET("/1.0/platform/usage", { params: { query: usageParams(q) } }));
}

export async function runUsageRollup(): Promise<{ records: number }> {
  return unwrap(await http().POST("/1.0/platform/usage/rollup"));
}

export async function listStaff(): Promise<StaffMember[]> {
  return unwrap(await http().GET("/1.0/platform/staff")).staff;
}

export async function listPlatformAudit(q: {
  account_id?: string | null;
  actor?: string | null;
  page_token?: string | null;
}): Promise<{ events: StaffAction[]; next_page_token: string | null }> {
  const query = { account_id: q.account_id || undefined, actor: q.actor || undefined, page_token: q.page_token || undefined, max_results: 50 };
  const data = unwrap(await http().GET("/1.0/platform/audit", { params: { query } }));
  return { events: data.events, next_page_token: data.next_page_token ?? null };
}

export async function listSupportAccess(accountId?: string | null): Promise<SupportAccess[]> {
  const query = accountId ? { account_id: accountId } : {};
  return unwrap(await http().GET("/1.0/platform/support-access", { params: { query } })).requests;
}

export async function requestSupportAccess(body: SupportRequestDraft): Promise<SupportAccess> {
  return unwrap(await http().POST("/1.0/platform/support-access", { body }));
}

export async function withdrawSupportAccess(id: string): Promise<SupportAccess> {
  return unwrap(await http().POST("/1.0/platform/support-access/{id}/withdraw", { params: { path: { id } } }));
}

export async function getSupportView(id: string): Promise<SupportAccountView> {
  return unwrap(await http().GET("/1.0/platform/support-access/{id}/view", { params: { path: { id } } }));
}

export async function listClosures(): Promise<AccountClosure[]> {
  return unwrap(await http().GET("/1.0/platform/closures")).closures;
}

export async function decideClosure(accountId: string, decision: "confirm" | "cancel"): Promise<AccountClosure> {
  const params = { params: { path: { id: accountId } } };
  return decision === "confirm"
    ? unwrap(await http().POST("/1.0/platform/accounts/{id}/closure/confirm", params))
    : unwrap(await http().POST("/1.0/platform/accounts/{id}/closure/cancel", params));
}

export async function listNotices(): Promise<Notice[]> {
  return unwrap(await http().GET("/1.0/platform/notices")).notices;
}

export async function publishNotice(body: NoticeDraft): Promise<Notice> {
  return unwrap(await http().POST("/1.0/platform/notices", { body }));
}

export async function withdrawNotice(id: string): Promise<void> {
  unwrap(await http().DELETE("/1.0/platform/notices/{id}", { params: { path: { id } } }));
}

export async function getFleet(): Promise<Fleet> {
  return unwrap(await http().GET("/1.0/platform/fleet"));
}

export async function createRelease(body: ReleaseDraft): Promise<Release> {
  return unwrap(await http().POST("/1.0/platform/releases", { body }));
}

export async function promoteRelease(id: string, ring: "canary" | "general"): Promise<Release> {
  return unwrap(await http().POST("/1.0/platform/releases/{id}/promote", { params: { path: { id } }, body: { ring } }));
}

export async function updateFleetSettings(accountId: string, body: FleetSettingsChange): Promise<FleetSettings> {
  return unwrap(await http().PATCH("/1.0/platform/accounts/{id}/fleet-settings", { params: { path: { id: accountId } }, body }));
}

export async function setFeatureFlag(accountId: string, flag: string, enabled: boolean): Promise<FeatureFlag> {
  return unwrap(await http().PUT("/1.0/platform/accounts/{id}/feature-flags/{flag}", { params: { path: { id: accountId, flag } }, body: { enabled } }));
}

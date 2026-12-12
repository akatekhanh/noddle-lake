import { accountLevel, http, unwrap } from "../client";
import type { AuditEvent, AuditOutcome, SystemTables } from "../types";

// The audit log (business-spec audit) and the system tables
// (business-spec system_catalog). listAuditEvents and listSystemTables are
// account-level (ACCOUNT_ADMIN); listWorkspaceAuditEvents needs
// WORKSPACE_ADMIN of that workspace and is called from its console.

/** Server-side filters of both audit listings; times are epoch ms (start inclusive, end exclusive). */
export type AuditQuery = {
  principal?: string;
  action?: string;
  outcome?: AuditOutcome;
  startTime?: number;
  endTime?: number;
  /** Account listing only: events whose calling workspace is this one. */
  workspaceId?: string;
  pageToken?: string | null;
  maxResults?: number;
};

export type AuditPage = { events: AuditEvent[]; next?: string };

function params(query: AuditQuery) {
  return {
    principal: query.principal || undefined,
    action: query.action || undefined,
    outcome: query.outcome,
    start_time: query.startTime,
    end_time: query.endTime,
    max_results: query.maxResults,
    page_token: query.pageToken ?? undefined,
  };
}

/** One page of the account's audit events, newest first. */
export async function listAuditEvents(query: AuditQuery): Promise<AuditPage> {
  const data = unwrap(
    await http().GET("/1.0/lake/audit-events", {
      params: { query: { ...params(query), workspace_id: query.workspaceId || undefined } },
      ...accountLevel,
    }),
  );
  return { events: data.events, next: data.next_page_token || undefined };
}

/** One page of the audit events whose calling workspace is `workspaceId`, newest first. */
export async function listWorkspaceAuditEvents(workspaceId: string, query: AuditQuery): Promise<AuditPage> {
  const data = unwrap(
    await http().GET("/1.0/lake/workspaces/{id}/audit-events", {
      params: { path: { id: workspaceId }, query: params(query) },
    }),
  );
  return { events: data.events, next: data.next_page_token || undefined };
}

/** The system tables with their columns and export state; no rows. */
export async function listSystemTables(): Promise<SystemTables> {
  return unwrap(await http().GET("/1.0/lake/system-tables", accountLevel));
}

import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { listAuditEvents, listWorkspaceAuditEvents, type AuditPage } from "@/lib/api/endpoints/audit";
import { toAuditQuery, type AuditFilters } from "./filters";

/** Which audit listing: the account's (ACCOUNT_ADMIN) or one workspace's (its WORKSPACE_ADMINs). */
export type AuditScope = { kind: "account" } | { kind: "workspace"; workspaceId: string };

export const auditKeys = {
  all: ["audit"] as const,
  page: (scope: AuditScope, filters: AuditFilters, pageToken: string | null) =>
    ["audit", scope.kind === "account" ? "account" : scope.workspaceId, filters, pageToken] as const,
};

/** Events per page: the data table's smallest page, so it never pages again on the client. */
export const AUDIT_PAGE_SIZE = 25;

/**
 * One page of audit events, newest first. A preset window is measured from
 * the moment of the fetch, so a refetch moves it forward.
 */
export function useAuditEvents(scope: AuditScope, filters: AuditFilters, pageToken: string | null) {
  return useQuery<AuditPage>({
    queryKey: auditKeys.page(scope, filters, pageToken),
    queryFn: () => {
      const query = { ...toAuditQuery(filters, Date.now()), pageToken, maxResults: AUDIT_PAGE_SIZE };
      return scope.kind === "account" ? listAuditEvents(query) : listWorkspaceAuditEvents(scope.workspaceId, { ...query, workspaceId: undefined });
    },
    placeholderData: keepPreviousData,
  });
}

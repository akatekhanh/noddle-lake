"use client";

import { ChevronLeft, ChevronRight } from "lucide-react";
import { Button, EmptyState } from "@/components/kit";
import { contract } from "@/generated/contract";
import { isApiError } from "@/lib/api/errors";
import { useUrlState } from "@/lib/url-state";
import { AuditEventSlideOver } from "./audit-event-slide-over";
import { AuditFilterBar } from "./audit-filter-bar";
import { AuditTable } from "./audit-table";
import { hasActiveFilters, PAGING_RESET, readAuditFilters } from "./filters";
import { useAuditEvents, type AuditScope } from "./queries";

type Props = {
  scope: AuditScope;
  /** Account listing: workspaces for the filter and the workspace column. */
  workspaces?: { id: string; name: string }[];
};

/**
 * An audit listing (business-spec audit): filters, one API page of events
 * newest first, keyset paging through ?cursor=, and the open event in a
 * slide-over (?event=). Shared by the account console and workspace settings.
 */
export function AuditLog({ scope, workspaces }: Props) {
  const { get, patch } = useUrlState();
  const filters = readAuditFilters(get);
  const cursor = get("cursor");
  const page = useAuditEvents(scope, filters, cursor);
  const rows = page.data?.events;
  const next = page.data?.next;
  const names = workspaces ? new Map(workspaces.map((w) => [w.id, w.name])) : null;
  const workspaceName = names ? (id: string) => names.get(id) ?? id : undefined;
  const openId = get("event");
  const open = openId ? (rows?.find((event) => event.event_id === openId) ?? null) : null;

  if (isApiError(page.error) && page.error.code === "PERMISSION_DENIED") {
    return (
      <EmptyState
        kind="no-permission"
        title="The audit log is for admins"
        description={
          scope.kind === "account"
            ? "Only account admins read the account's audit log."
            : "Only this workspace's admins read its audit log. Ask a workspace admin if you need an event."
        }
      />
    );
  }

  return (
    <>
      <AuditFilterBar
        filters={filters}
        workspaces={scope.kind === "account" ? (workspaces ?? []) : undefined}
        onChange={(changes) => patch({ ...changes, ...PAGING_RESET, a_page: null })}
        onRefresh={() => void page.refetch()}
        refreshing={page.isFetching && !page.isPending}
      />
      <AuditTable
        rows={rows}
        error={page.error}
        onRetry={() => void page.refetch()}
        onOpen={(event) => patch({ event: event.event_id }, "push")}
        filtered={hasActiveFilters(filters)}
        workspaceName={workspaceName}
        activeId={openId}
      />
      {cursor || next ? (
        <nav aria-label="Audit event pages" className="mt-2 flex items-center justify-end gap-2">
          <Button size="sm" icon={ChevronLeft} disabled={!cursor} onClick={() => patch({ ...PAGING_RESET }, "push")}>
            Newest
          </Button>
          <Button size="sm" icon={ChevronRight} disabled={!next} onClick={() => patch({ cursor: next ?? null, event: null }, "push")}>
            Older
          </Button>
        </nav>
      ) : null}
      <p className="mt-2 text-xs text-muted">
        One event per API call, newest first, whatever its outcome. Events are kept {contract.audit.retentionDaysDefault} days by default
        and also reach the system table system.access.audit.
      </p>
      <AuditEventSlideOver event={open} onClose={() => patch({ event: null })} workspaceName={workspaceName} />
    </>
  );
}

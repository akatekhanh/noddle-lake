"use client";

import { Avatar, Card, DataTable, EmptyState, StatusPill, Toolbar, type Column } from "@/components/kit";
import { CopyId } from "@/components/patterns";
import { includesText } from "@/lib/format";
import type { ScimServicePrincipal } from "@/lib/api/types";
import { useUrlState } from "@/lib/url-state";
import { AccountAdminChip } from "./account-admin";
import { useServicePrincipals } from "./identity-queries";
import { ServicePrincipalSlideOver } from "./sp-slide-over";

const columns: Column<ScimServicePrincipal>[] = [
  {
    id: "name",
    header: "Service principal",
    cell: (row) => (
      <span className="flex items-start gap-2">
        <Avatar name={row.displayName ?? "?"} kind="service_principal" size="md" />
        <span className="flex min-w-0 flex-col items-start gap-1">
          <span className="font-medium break-all text-ink">{row.displayName}</span>
          <AccountAdminChip identity={row} />
        </span>
      </span>
    ),
    sortValue: (row) => (row.displayName ?? "").toLowerCase(),
  },
  {
    id: "app",
    header: "Application id",
    flex: true,
    cell: (row) => (row.applicationId ? <CopyId value={row.applicationId} label={`Copy application id of ${row.displayName}`} /> : <span className="text-muted">-</span>),
  },
  { id: "status", header: "Status", cell: (row) => <StatusPill status={row.active === false ? "suspended" : "active"} label={row.active === false ? "Deactivated" : "Active"} /> },
];

/** Account service principals: list; one opens in a slide-over (?drawer=<id>) with secrets and roles. */
export function ServicePrincipalsTab() {
  const sps = useServicePrincipals();
  const { get, patch } = useUrlState();
  const filter = get("q") ?? "";
  const rows = sps.data?.filter((sp) => includesText(`${sp.displayName ?? ""} ${sp.applicationId ?? ""}`, filter));
  return (
    <>
      <Toolbar search={{ value: filter, onChange: (value) => patch({ q: value, page: null }), placeholder: "Filter service principals" }} />
      <Card flush>
        <DataTable
          aria-label="Service principals"
          urlPrefix="sp_"
          columns={columns}
          rows={rows}
          rowKey={(row) => row.id ?? ""}
          error={sps.error}
          onRetry={() => void sps.refetch()}
          onRowClick={(row) => patch({ drawer: row.id ?? null }, "push")}
          activeKey={get("drawer")}
          defaultSort={{ id: "name", desc: false }}
          empty={
            filter ? (
              <EmptyState kind="no-matches" description={`No service principal matches "${filter}".`} />
            ) : (
              <EmptyState kind="no-data" title="No service principals" description="Create one for jobs and automation that should not run as a person." />
            )
          }
        />
      </Card>
      <ServicePrincipalSlideOver id={get("drawer")} onClose={() => patch({ drawer: null })} />
    </>
  );
}

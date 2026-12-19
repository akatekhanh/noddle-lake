"use client";

import { Lock } from "lucide-react";
import { Chip, EmptyState, PageHeader, Skeleton, TabPanel, Tabs, useRecordRecent } from "@/components/kit";
import { CopyButton, LockedState, PrincipalChip, RelativeTime } from "@/components/patterns";
import { PermissionsPanel } from "@/features/permissions/permissions-panel";
import { useAccess } from "@/features/permissions/use-access";
import { fullName } from "../paths";
import { useCatalogHref } from "../use-catalog-href";
import { useTable, useTablePolicies } from "../queries";
import { SYSTEM_GRANTABLE, SystemCatalogNote, SystemChip, useSystemCatalogState } from "../system/system-catalog";
import { QueryFailure } from "../shared/query-state";
import { ObjectTitle } from "../shared/object-title";
import { tableKind } from "../tree/tree-node";
import { useDetailTab } from "../shared/use-detail-tab";
import { CreateMetricViewAction } from "../metric-view/create-metric-view";
import { MetricViewDetail } from "../metric-view/metric-view-detail";
import { METRIC_VIEW_TYPE } from "@/lib/api/endpoints/metric-views";
import { YourAccess } from "../shared/your-access";
import { ColumnsTable } from "./columns-table";
import { DraftDescriptionsAction } from "./draft/draft-action";
import { PoliciesPanel } from "./policies-panel";
import { QueryAction } from "./query-action";
import { QualityTab } from "@/features/quality/quality-tab";
import { TableOverview } from "./table-overview";

const TABS = ["overview", "columns", "permissions", "policies", "quality"] as const;

type Props = { catalog: string; schema: string; table: string };

/**
 * A table: Overview (about, schema summary, policies, properties), Columns,
 * Permissions and Policies (?tab=). Reading it needs SELECT; its
 * permissions and policies need MANAGE instead, so those tabs still work
 * when the table itself cannot be read. "Query" opens a SQL tab with a
 * sample query (?table= on the SQL page). Permission cues
 * (architecture.yaml#web_app.access_cues): "Your access" in the header
 * facts from the caller's effective permissions; Query disabled without
 * SELECT, naming the privilege; Policies locked without MANAGE.
 */
export function TableDetail(props: Props) {
  // A metric view is a table entry too (table_type METRIC_VIEW): its own page.
  const info = useTable(fullName(props.catalog, props.schema, props.table));
  if (info.data?.table_type === METRIC_VIEW_TYPE) return <MetricViewDetail catalog={props.catalog} schema={props.schema} name={props.table} />;
  return <PlainTableDetail {...props} />;
}

function PlainTableDetail({ catalog, schema, table }: Props) {
  const name = fullName(catalog, schema, table);
  const catalogHref = useCatalogHref();
  const info = useTable(name);
  const data = info.data;
  const access = useAccess("table", name, { owner: data?.owner, browseOnly: data?.browse_only });
  const { system, settled } = useSystemCatalogState(catalog);
  // Policies are MANAGE's to read: skip the call (and its 403) for everyone else.
  const policies = useTablePolicies(name, settled && !system && access.can.manage && data !== undefined);
  const [tab, setTab] = useDetailTab(TABS, "overview");
  useRecordRecent({ href: catalogHref(catalog, schema, table), label: name, kind: "Table", area: "catalog" });
  const maskCount = policies.data?.column_masks.length ?? 0;
  const hasFilter = Boolean(policies.data?.row_filter);
  const policiesLocked = access.known && !access.can.manage;
  const failure = info.isError ? (
    <QueryFailure error={info.error} onRetry={() => void info.refetch()} what="table" privilege="READ METADATA" securable={name} type="table" />
  ) : null;

  return (
    <>
      <PageHeader
        title={<ObjectTitle kind={data ? tableKind(data.table_type) : "table"} name={table} browseOnly={data?.browse_only} />}
        breadcrumbs={[
          { label: "Catalog", href: catalogHref() },
          { label: catalog, href: catalogHref(catalog) },
          { label: schema, href: catalogHref(catalog, schema) },
          { label: table },
        ]}
        badges={
          <>
            <CopyButton value={name} label="Copy full name" />
            {system ? <SystemChip /> : null}
            {data ? <Chip>{data.table_type.toLowerCase()}</Chip> : null}
            {data ? <Chip>{data.data_source_format.toLowerCase()}</Chip> : null}
            {hasFilter ? <Chip tone="accent">row filter</Chip> : null}
            {maskCount > 0 ? <Chip tone="accent">{maskCount === 1 ? "1 column mask" : `${maskCount} column masks`}</Chip> : null}
          </>
        }
        description={data?.comment}
        facts={
          data ? (
            [
              { label: "Owner", value: <PrincipalChip name={data.owner} /> },
              { label: "Columns", value: data.columns?.length ?? 0 },
              { label: "Updated", value: <RelativeTime ms={data.updated_at ?? data.created_at} /> },
              { label: "Your access", value: <YourAccess access={access} /> },
            ]
          ) : info.isPending ? (
            <Skeleton className="h-4 w-48" />
          ) : null
        }
        actions={
          data ? (
            <>
              <DraftDescriptionsAction table={data} fullName={name} access={access} system={system} />
              <CreateMetricViewAction table={data} fullName={name} access={access} system={system} />
              <QueryAction table={name} access={access} />
            </>
          ) : null
        }
      />
      {system ? <SystemCatalogNote /> : null}
      <Tabs
        aria-label="Table sections"
        value={tab}
        onValueChange={setTab}
        items={[
          { value: "overview", label: "Overview" },
          { value: "columns", label: "Columns", count: data?.columns?.length },
          { value: "permissions", label: "Permissions" },
          {
            value: "policies",
            label: "Policies",
            count: policies.data ? maskCount + (hasFilter ? 1 : 0) : undefined,
            icon: policiesLocked && !system ? Lock : undefined,
          },
          { value: "quality", label: "Quality" },
        ]}
      >
        <TabPanel value="overview">
          {failure ??
            (data ? (
              <TableOverview table={data} fullName={name} policies={policies.data} system={system} browseOnly={access.browseOnly} policiesLocked={policiesLocked} />
            ) : (
              <Skeleton className="h-40 w-full" />
            ))}
        </TabPanel>
        <TabPanel value="columns">
          {failure ?? <ColumnsTable columns={data?.columns} maskedColumns={policies.data?.column_masks.map((m) => m.column) ?? []} />}
        </TabPanel>
        <TabPanel value="permissions">
          <PermissionsPanel type="table" fullName={name} owner={data?.owner} grantable={system ? SYSTEM_GRANTABLE : undefined} />
        </TabPanel>
        <TabPanel value="policies">
          {system ? (
            <EmptyState kind="no-data" compact title="No policies on system tables" description="System tables take no row filter or column mask; who reads them is decided by SELECT grants alone." />
          ) : policiesLocked ? (
            <LockedState
              privilege="MANAGE"
              securable={name}
              ask={access.ask}
              note="Its row filter and column masks still apply to your queries."
            />
          ) : settled && (access.known || access.error) ? (
            <PoliciesPanel table={name} columns={data?.columns} owner={data?.owner} />
          ) : (
            <Skeleton className="h-40 w-full" />
          )}
        </TabPanel>
        <TabPanel value="quality">
          {failure ?? (data ? <QualityTab table={data} fullName={name} access={access} system={system} /> : <Skeleton className="h-40 w-full" />)}
        </TabPanel>
      </Tabs>
    </>
  );
}

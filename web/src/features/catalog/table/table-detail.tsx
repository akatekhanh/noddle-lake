"use client";

import { Table2 } from "lucide-react";
import Link from "next/link";
import { Chip, EmptyState, PageHeader, Skeleton, TabPanel, Tabs } from "@/components/kit";
import { PermissionsPanel } from "@/features/permissions/permissions-panel";
import { formatTimestamp } from "@/lib/format";
import { fullName } from "../paths";
import { useCatalogHref } from "../use-catalog-href";
import { useTable, useTablePolicies } from "../queries";
import { SYSTEM_GRANTABLE, SystemCatalogNote, SystemChip, useSystemCatalogState } from "../system/system-catalog";
import { DetailsList } from "../shared/details-list";
import { QueryFailure } from "../shared/query-state";
import { useDetailTab } from "../shared/use-detail-tab";
import { ColumnsTable } from "./columns-table";
import { PoliciesPanel } from "./policies-panel";

const TABS = ["columns", "details", "permissions", "policies"] as const;

type Props = { catalog: string; schema: string; table: string };

/**
 * A table. Reading it needs SELECT; its permissions and policies need MANAGE
 * instead, so those tabs still work when the table itself cannot be read.
 */
export function TableDetail({ catalog, schema, table }: Props) {
  const name = fullName(catalog, schema, table);
  const catalogHref = useCatalogHref();
  const info = useTable(name);
  const { system, settled } = useSystemCatalogState(catalog);
  const policies = useTablePolicies(name, settled && !system);
  const [tab, setTab] = useDetailTab(TABS, "columns");
  const data = info.data;
  const maskCount = policies.data?.column_masks.length ?? 0;
  const hasFilter = Boolean(policies.data?.row_filter);

  return (
    <>
      <PageHeader
        title={table}
        icon={Table2}
        eyebrow={
          <>
            Table in{" "}
            <Link href={catalogHref(catalog)} className="underline decoration-border underline-offset-2 hover:decoration-accent">
              {catalog}
            </Link>
            .
            <Link href={catalogHref(catalog, schema)} className="underline decoration-border underline-offset-2 hover:decoration-accent">
              {schema}
            </Link>
          </>
        }
        description={data?.comment}
        facts={
          data ? (
            <>
              <span>
                Owner <span className="font-medium text-ink">{data.owner}</span>
              </span>
              {system ? <SystemChip /> : null}
              <Chip>{data.table_type.toLowerCase()}</Chip>
              <Chip>{data.data_source_format.toLowerCase()}</Chip>
              {hasFilter ? <Chip tone="accent">row filter</Chip> : null}
              {maskCount > 0 ? <Chip tone="accent">{maskCount === 1 ? "1 column mask" : `${maskCount} column masks`}</Chip> : null}
            </>
          ) : info.isPending ? (
            <Skeleton className="h-4 w-48" />
          ) : null
        }
      />
      {system ? <SystemCatalogNote /> : null}
      <Tabs
        aria-label="Table sections"
        value={tab}
        onValueChange={setTab}
        items={[
          { value: "columns", label: "Columns", count: data?.columns?.length },
          { value: "details", label: "Details" },
          { value: "permissions", label: "Permissions" },
          { value: "policies", label: "Policies" },
        ]}
      >
        <TabPanel value="columns">
          {info.isError ? (
            <QueryFailure error={info.error} onRetry={() => void info.refetch()} what="table" privilege="SELECT" />
          ) : (
            <ColumnsTable columns={data?.columns} maskedColumns={policies.data?.column_masks.map((m) => m.column) ?? []} />
          )}
        </TabPanel>
        <TabPanel value="details">
          {info.isError ? (
            <QueryFailure error={info.error} what="table" privilege="SELECT" />
          ) : data ? (
            <DetailsList
              properties={data.properties}
              items={[
                { label: "Full name", value: name, mono: true },
                { label: "Owner", value: data.owner },
                { label: "Type", value: `${data.table_type} ${data.data_source_format}` },
                { label: "Created", value: `${formatTimestamp(data.created_at)} by ${data.created_by ?? "-"}` },
                { label: "Updated", value: data.updated_at ? `${formatTimestamp(data.updated_at)} by ${data.updated_by ?? "-"}` : "-" },
                { label: "Table id", value: data.table_id, mono: true },
                { label: "Storage location", value: data.storage_location, mono: true },
              ]}
            />
          ) : (
            <Skeleton className="h-40 w-full" />
          )}
        </TabPanel>
        <TabPanel value="permissions">
          <PermissionsPanel type="table" fullName={name} owner={data?.owner} grantable={system ? SYSTEM_GRANTABLE : undefined} />
        </TabPanel>
        <TabPanel value="policies">
          {system ? (
            <EmptyState kind="no-data" compact title="No policies on system tables" description="System tables take no row filter or column mask; who reads them is decided by SELECT grants alone." />
          ) : settled ? (
            <PoliciesPanel table={name} columns={data?.columns} />
          ) : (
            <Skeleton className="h-40 w-full" />
          )}
        </TabPanel>
      </Tabs>
    </>
  );
}

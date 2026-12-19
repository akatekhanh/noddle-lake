"use client";

import { PageHeader, Skeleton, TabPanel, Tabs } from "@/components/kit";
import { PermissionsPanel } from "@/features/permissions/permissions-panel";
import { useAccess } from "@/features/permissions/use-access";
import { CopyButton, PrincipalChip, RelativeTime } from "@/components/patterns";
import { formatTimestamp } from "@/lib/format";
import { fullName } from "../paths";
import { useCatalogHref } from "../use-catalog-href";
import { useSchema } from "../queries";
import { SYSTEM_GRANTABLE, SystemCatalogNote, SystemChip, useIsSystemCatalog } from "../system/system-catalog";
import { DetailsList } from "../shared/details-list";
import { ObjectTitle } from "../shared/object-title";
import { useTablePages } from "../paging";
import { useFunctions, useModels, useVolumes } from "../objects/queries";
import { QueryFailure } from "../shared/query-state";
import { YourAccessFact } from "../shared/your-access";
import { useDetailTab } from "../shared/use-detail-tab";
import { FunctionsList, ModelsList, VolumesList } from "../objects/object-lists";
import { TablesList } from "./tables-list";

const TABS = ["tables", "volumes", "functions", "models", "details", "permissions"] as const;

export function SchemaDetail({ catalog, schema }: { catalog: string; schema: string }) {
  const info = useSchema(catalog, schema);
  const [tab, setTab] = useDetailTab(TABS, "tables");
  const name = fullName(catalog, schema);
  const catalogHref = useCatalogHref();
  const system = useIsSystemCatalog(catalog);
  const crumbs = [{ label: "Catalog", href: catalogHref() }, { label: catalog, href: catalogHref(catalog) }, { label: schema }];
  const access = useAccess("schema", name, { owner: info.data?.owner, browseOnly: info.data?.browse_only });
  // Tab counts from the listings the tabs use (cached, so no extra calls once a tab was seen).
  const tables = useTablePages(catalog, schema);
  const counts = {
    tables: tables.rows && !tables.hasMore ? tables.rows.length : undefined,
    volumes: useVolumes(catalog, schema).data?.length,
    functions: useFunctions(catalog, schema).data?.length,
    models: useModels(catalog, schema).data?.length,
  };

  if (info.isError) {
    return (
      <>
        <PageHeader title={<ObjectTitle kind="schema" name={schema} />} breadcrumbs={crumbs} />
        <QueryFailure error={info.error} onRetry={() => void info.refetch()} what="schema" privilege="USE SCHEMA and USE CATALOG" securable={name} type="schema" />
      </>
    );
  }

  const data = info.data;
  return (
    <>
      <PageHeader
        title={<ObjectTitle kind="schema" name={schema} browseOnly={data?.browse_only} />}
        breadcrumbs={crumbs}
        badges={<CopyButton value={name} label="Copy full name" />}
        description={data?.comment}
        facts={
          data ? (
            <>
              <span className="inline-flex items-center gap-1">
                Owner <PrincipalChip name={data.owner} />
              </span>
              <span>
                Updated <RelativeTime ms={data.updated_at ?? data.created_at} />
              </span>
              {system ? <SystemChip /> : null}
              <YourAccessFact access={access} />
            </>
          ) : (
            <Skeleton className="h-4 w-32" />
          )
        }
      />
      {system ? <SystemCatalogNote /> : null}
      <Tabs
        aria-label="Schema sections"
        value={tab}
        onValueChange={setTab}
        items={[
          { value: "tables", label: "Tables", count: counts.tables },
          { value: "volumes", label: "Volumes", count: counts.volumes },
          { value: "functions", label: "Functions", count: counts.functions },
          { value: "models", label: "Models", count: counts.models },
          { value: "details", label: "Details" },
          { value: "permissions", label: "Permissions" },
        ]}
      >
        <TabPanel value="tables">
          <TablesList catalog={catalog} schema={schema} />
        </TabPanel>
        <TabPanel value="volumes">
          <VolumesList catalog={catalog} schema={schema} />
        </TabPanel>
        <TabPanel value="functions">
          <FunctionsList catalog={catalog} schema={schema} />
        </TabPanel>
        <TabPanel value="models">
          <ModelsList catalog={catalog} schema={schema} />
        </TabPanel>
        <TabPanel value="details">
          {data ? (
            <DetailsList
              properties={data.properties}
              items={[
                { label: "Full name", value: data.full_name, mono: true },
                { label: "Owner", value: data.owner },
                { label: "Created", value: `${formatTimestamp(data.created_at)} by ${data.created_by ?? "-"}` },
                { label: "Updated", value: data.updated_at ? `${formatTimestamp(data.updated_at)} by ${data.updated_by ?? "-"}` : "-" },
                { label: "Schema id", value: data.schema_id, mono: true },
              ]}
            />
          ) : (
            <Skeleton className="h-40 w-full" />
          )}
        </TabPanel>
        <TabPanel value="permissions">
          <PermissionsPanel type="schema" fullName={name} owner={data?.owner} grantable={system ? SYSTEM_GRANTABLE : undefined} />
        </TabPanel>
      </Tabs>
    </>
  );
}

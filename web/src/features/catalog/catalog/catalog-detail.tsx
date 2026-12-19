"use client";

import { Cable, Database, Plus, Trash2 } from "lucide-react";
import { useState } from "react";
import { Chip, PageHeader, Skeleton, TabPanel, Tabs } from "@/components/kit";
import { PermissionsPanel } from "@/features/permissions/permissions-panel";
import { useAccess } from "@/features/permissions/use-access";
import { CopyButton, GatedButton, PrincipalChip, RelativeTime } from "@/components/patterns";
import { formatTimestamp } from "@/lib/format";
import { useCatalogHref } from "../use-catalog-href";
import { foreignSource, isInstanceCatalog } from "../foreign/foreign-catalog";
import { DetailsList, type DetailItem } from "../shared/details-list";
import { ObjectTitle } from "../shared/object-title";
import { useSchemaPages } from "../paging";
import { catalogNodeKind } from "../tree/tree-node";
import { QueryFailure } from "../shared/query-state";
import { YourAccessFact } from "../shared/your-access";
import { useDetailTab } from "../shared/use-detail-tab";
import { useCatalog } from "../queries";
import { isSystemCatalog, SYSTEM_GRANTABLE, SystemCatalogNote, SystemChip } from "../system/system-catalog";
import { CreateSchemaDialog } from "./create-schema-dialog";
import { DeleteCatalogDialog } from "./delete-catalog-dialog";
import { SchemasList } from "./schemas-list";
import { WorkspacesPanel } from "./workspaces-panel";

const TABS = ["schemas", "details", "permissions", "workspaces"] as const;

export function CatalogDetail({ catalog }: { catalog: string }) {
  const info = useCatalog(catalog);
  const access = useAccess("catalog", catalog, { owner: info.data?.owner, browseOnly: info.data?.browse_only });
  const [tab, setTab] = useDetailTab(TABS, "schemas");
  const catalogHref = useCatalogHref();
  const crumbs = [{ label: "Catalog", href: catalogHref() }, { label: catalog }];
  const [creating, setCreating] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const schemas = useSchemaPages(catalog);
  const system = isSystemCatalog(info.data);
  const kind = info.data ? catalogNodeKind(info.data) : "catalog";
  const instance = isInstanceCatalog(info.data);
  const foreign = foreignSource(info.data);
  // Foreign catalogs mirror a remote database: their schemas come from it, never from here.
  const offersCreateSchema = info.data !== undefined && !system && !foreign;
  const canCreateSchema = offersCreateSchema && access.can.createSchema;
  // The system catalog is never dropped; a database instance's catalog goes with its instance.
  const offersDelete = info.data !== undefined && !system && !isInstanceCatalog(info.data);
  const reason = (privilege: string) => `${access.missing(privilege) ?? ""}${access.known ? ` ${access.ask}` : ""}`;

  if (info.isError) {
    return (
      <>
        <PageHeader title={<ObjectTitle kind="catalog" name={catalog} />} breadcrumbs={crumbs} />
        <QueryFailure error={info.error} onRetry={() => void info.refetch()} what="catalog" privilege="BROWSE or USE CATALOG" securable={catalog} type="catalog" />
      </>
    );
  }

  const data = info.data;
  return (
    <>
      <PageHeader
        title={<ObjectTitle kind={kind} name={catalog} browseOnly={data?.browse_only} />}
        breadcrumbs={crumbs}
        badges={<CopyButton value={catalog} label="Copy catalog name" />}
        description={data?.comment ?? undefined}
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
              {instance ? (
                <Chip icon={Database}>Database instance</Chip>
              ) : foreign ? (
                <Chip icon={Cable}>
                  Foreign · {foreign.connection}/{foreign.database}
                </Chip>
              ) : null}
              <Chip tone={data.isolation_mode === "ISOLATED" ? "accent" : "neutral"}>
                {data.isolation_mode === "ISOLATED" ? "Isolated" : "Open to all workspaces"}
              </Chip>
              <YourAccessFact access={access} />
            </>
          ) : (
            <Skeleton className="h-4 w-48" />
          )
        }
        actions={
          offersCreateSchema || offersDelete ? (
            <>
              {offersDelete ? (
                <GatedButton allowed={access.can.manage} checking={access.loading} reason={reason("MANAGE")} icon={Trash2} onClick={() => setDeleting(true)}>
                  Delete catalog
                </GatedButton>
              ) : null}
              {offersCreateSchema ? (
                <GatedButton allowed={canCreateSchema} checking={access.loading} reason={reason("CREATE SCHEMA")} variant="primary" icon={Plus} onClick={() => setCreating(true)}>
                  Create schema
                </GatedButton>
              ) : null}
            </>
          ) : null
        }
      />
      {system ? <SystemCatalogNote /> : null}
      <Tabs
        aria-label="Catalog sections"
        value={tab}
        onValueChange={setTab}
        items={[
          { value: "schemas", label: "Schemas", count: schemas.rows && !schemas.hasMore ? schemas.rows.length : undefined },
          { value: "details", label: "Details" },
          { value: "permissions", label: "Permissions" },
          { value: "workspaces", label: "Workspaces" },
        ]}
      >
        <TabPanel value="schemas">
          <SchemasList catalog={catalog} canCreate={canCreateSchema} onCreate={() => setCreating(true)} />
        </TabPanel>
        <TabPanel value="details">
          {data ? (
            <DetailsList
              properties={data.properties}
              items={[
                { label: "Name", value: data.name },
                { label: "Owner", value: data.owner },
                { label: "Type", value: system ? "System catalog (read-only)" : instance ? "Database instance catalog (read-only)" : foreign ? "Foreign catalog (read-only)" : "Managed catalog" },
                ...foreignItems(foreign),
                { label: "Isolation", value: data.isolation_mode === "ISOLATED" ? "Isolated" : "Open" },
                { label: "Created", value: `${formatTimestamp(data.created_at)} by ${data.created_by ?? "-"}` },
                { label: "Updated", value: data.updated_at ? `${formatTimestamp(data.updated_at)} by ${data.updated_by ?? "-"}` : "-" },
                { label: "Catalog id", value: data.id, mono: true },
                ...(foreign ? [] : [{ label: "Storage location", value: data.storage_location, mono: true }]),
              ]}
            />
          ) : (
            <Skeleton className="h-40 w-full" />
          )}
        </TabPanel>
        <TabPanel value="permissions">
          <PermissionsPanel type="catalog" fullName={catalog} owner={data?.owner} grantable={system ? SYSTEM_GRANTABLE : undefined} />
        </TabPanel>
        <TabPanel value="workspaces">{data ? <WorkspacesPanel catalog={data} readOnly={system} /> : <Skeleton className="h-40 w-full" />}</TabPanel>
      </Tabs>
      <CreateSchemaDialog catalog={catalog} open={creating} onOpenChange={setCreating} />
      {data ? <DeleteCatalogDialog catalog={data} open={deleting} onOpenChange={setDeleting} /> : null}
    </>
  );
}

/** A foreign catalog's connection and remote database (ADR-032). */
function foreignItems(foreign: ReturnType<typeof foreignSource>): DetailItem[] {
  if (!foreign) return [];
  return [
    { label: "Connection", value: foreign.connection, mono: true },
    { label: "Database", value: foreign.database, mono: true },
  ];
}

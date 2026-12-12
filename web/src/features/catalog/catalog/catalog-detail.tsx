"use client";

import { Cable, Library, Plus, Trash2 } from "lucide-react";
import { useState } from "react";
import { Button, Chip, PageHeader, Skeleton, TabPanel, Tabs } from "@/components/kit";
import { PermissionsPanel } from "@/features/permissions/permissions-panel";
import { useEffectivePermissions } from "@/features/permissions/queries";
import { holdsPrivilege } from "@/features/permissions/privileges";
import { formatTimestamp } from "@/lib/format";
import { foreignSource, isInstanceCatalog } from "../foreign/foreign-catalog";
import { DetailsList, type DetailItem } from "../shared/details-list";
import { QueryFailure } from "../shared/query-state";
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
  const effective = useEffectivePermissions("catalog", catalog);
  const [tab, setTab] = useDetailTab(TABS, "schemas");
  const [creating, setCreating] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const system = isSystemCatalog(info.data);
  const foreign = foreignSource(info.data);
  // Foreign catalogs mirror a remote database: their schemas come from it, never from here.
  const canCreateSchema = !system && !foreign && holdsPrivilege(effective.data, "CREATE SCHEMA");
  // The system catalog is never dropped; a database instance's catalog goes with its instance.
  const canDelete = info.data !== undefined && !system && !isInstanceCatalog(info.data) && holdsPrivilege(effective.data, "MANAGE");

  if (info.isError) {
    return (
      <>
        <PageHeader title={catalog} icon={Library} eyebrow="Catalog" />
        <QueryFailure error={info.error} onRetry={() => void info.refetch()} what="catalog" privilege="BROWSE or USE CATALOG" />
      </>
    );
  }

  const data = info.data;
  return (
    <>
      <PageHeader
        title={catalog}
        icon={Library}
        eyebrow="Catalog"
        description={data?.comment ?? undefined}
        facts={
          data ? (
            <>
              <span>
                Owner <span className="font-medium text-ink">{data.owner}</span>
              </span>
              {system ? <SystemChip /> : null}
              {foreign ? (
                <Chip tone="accent">
                  <Cable aria-hidden className="mr-1 inline size-3" />
                  Foreign · {foreign.connection}/{foreign.database}
                </Chip>
              ) : null}
              <Chip tone={data.isolation_mode === "ISOLATED" ? "accent" : "neutral"}>
                {data.isolation_mode === "ISOLATED" ? "Isolated" : "Open to all workspaces"}
              </Chip>
              {data.browse_only ? <Chip>Browse only</Chip> : null}
            </>
          ) : (
            <Skeleton className="h-4 w-48" />
          )
        }
        actions={
          canCreateSchema || canDelete ? (
            <>
              {canDelete ? (
                <Button icon={Trash2} onClick={() => setDeleting(true)}>
                  Delete catalog
                </Button>
              ) : null}
              {canCreateSchema ? (
                <Button variant="primary" icon={Plus} onClick={() => setCreating(true)}>
                  Create schema
                </Button>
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
          { value: "schemas", label: "Schemas" },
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
                { label: "Type", value: system ? "System catalog (read-only)" : foreign ? "Foreign catalog (read-only)" : "Managed catalog" },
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

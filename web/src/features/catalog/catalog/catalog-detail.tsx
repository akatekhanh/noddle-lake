"use client";

import { Library, Plus } from "lucide-react";
import { useState } from "react";
import { Button, Chip, PageHeader, Skeleton, TabPanel, Tabs } from "@/components/kit";
import { PermissionsPanel } from "@/features/permissions/permissions-panel";
import { useEffectivePermissions } from "@/features/permissions/queries";
import { holdsPrivilege } from "@/features/permissions/privileges";
import { formatTimestamp } from "@/lib/format";
import { DetailsList } from "../shared/details-list";
import { QueryFailure } from "../shared/query-state";
import { useDetailTab } from "../shared/use-detail-tab";
import { useCatalog } from "../queries";
import { CreateSchemaDialog } from "./create-schema-dialog";
import { SchemasList } from "./schemas-list";
import { WorkspacesPanel } from "./workspaces-panel";

const TABS = ["schemas", "details", "permissions", "workspaces"] as const;

export function CatalogDetail({ catalog }: { catalog: string }) {
  const info = useCatalog(catalog);
  const effective = useEffectivePermissions("catalog", catalog);
  const [tab, setTab] = useDetailTab(TABS, "schemas");
  const [creating, setCreating] = useState(false);
  const canCreateSchema = holdsPrivilege(effective.data, "CREATE SCHEMA");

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
          canCreateSchema ? (
            <Button variant="primary" icon={Plus} onClick={() => setCreating(true)}>
              Create schema
            </Button>
          ) : null
        }
      />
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
                { label: "Isolation", value: data.isolation_mode === "ISOLATED" ? "Isolated" : "Open" },
                { label: "Created", value: `${formatTimestamp(data.created_at)} by ${data.created_by ?? "-"}` },
                { label: "Updated", value: data.updated_at ? `${formatTimestamp(data.updated_at)} by ${data.updated_by ?? "-"}` : "-" },
                { label: "Catalog id", value: data.id, mono: true },
                { label: "Storage location", value: data.storage_location, mono: true },
              ]}
            />
          ) : (
            <Skeleton className="h-40 w-full" />
          )}
        </TabPanel>
        <TabPanel value="permissions">
          <PermissionsPanel type="catalog" fullName={catalog} owner={data?.owner} />
        </TabPanel>
        <TabPanel value="workspaces">{data ? <WorkspacesPanel catalog={data} /> : <Skeleton className="h-40 w-full" />}</TabPanel>
      </Tabs>
      <CreateSchemaDialog catalog={catalog} open={creating} onOpenChange={setCreating} />
    </>
  );
}

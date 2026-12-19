"use client";

import { Trash2 } from "lucide-react";
import { useRouter } from "next/navigation";
import { useState } from "react";
import { Chip, ConfirmDialog, PageHeader, Skeleton, TabPanel, Tabs, useRecordRecent, useToast } from "@/components/kit";
import { CopyButton, GatedButton, PrincipalChip, RelativeTime } from "@/components/patterns";
import { PermissionsPanel } from "@/features/permissions/permissions-panel";
import { useAccess } from "@/features/permissions/use-access";
import { isApiError } from "@/lib/api/errors";
import { fullName } from "../paths";
import { ObjectTitle } from "../shared/object-title";
import { QueryFailure } from "../shared/query-state";
import { useDetailTab } from "../shared/use-detail-tab";
import { YourAccess } from "../shared/your-access";
import { QueryAction } from "../table/query-action";
import { useCatalogHref } from "../use-catalog-href";
import { DefinitionTab } from "./definition-tab";
import { MetricViewOverview } from "./metric-view-overview";
import { useDeleteMetricView, useMetricView } from "./queries";

const TABS = ["overview", "definition", "permissions"] as const;

type Props = { catalog: string; schema: string; name: string };

/**
 * A metric view (table_type METRIC_VIEW): Overview (dimensions, measures,
 * sources, filter, joins), Definition (YAML editor with live validation,
 * Save, Preview on a SQL warehouse) and Permissions (granted as a table).
 * Editing and Delete need MANAGE, shown disabled with the reason without it
 * (architecture.yaml#web_app.access_cues). Query opens a SQL tab on its first
 * dimension and measure (SELECT needed, else disabled with the reason).
 */
export function MetricViewDetail({ catalog, schema, name }: Props) {
  const full = fullName(catalog, schema, name);
  const catalogHref = useCatalogHref();
  const router = useRouter();
  const { toast } = useToast();
  const info = useMetricView(full);
  const view = info.data;
  const access = useAccess("table", full, { owner: view?.owner, browseOnly: view?.browse_only });
  const [tab, setTab] = useDetailTab(TABS, "overview");
  const [deleting, setDeleting] = useState(false);
  const remove = useDeleteMetricView(full, catalog, schema);
  useRecordRecent({ href: catalogHref(catalog, schema, name), label: full, kind: "Metric view", area: "catalog" });

  const failure = info.isError ? (
    <QueryFailure error={info.error} onRetry={() => void info.refetch()} what="metric view" privilege="READ METADATA" securable={full} type="table" />
  ) : null;
  const manageReason = access.can.manage ? "" : access.known || access.browseOnly ? `Deleting needs MANAGE on table ${full} (its owner holds it). ${access.ask}` : (access.missing("MANAGE") ?? "");
  const deleteError = remove.error && isApiError(remove.error) && remove.error.code === "PERMISSION_DENIED" ? Object.assign(new Error(`Deleting needs MANAGE on table ${full}. ${access.ask}`), { title: "Permission needed" }) : remove.error;

  return (
    <>
      <PageHeader
        title={<ObjectTitle kind="metric_view" name={name} browseOnly={view?.browse_only} />}
        breadcrumbs={[
          { label: "Catalog", href: catalogHref() },
          { label: catalog, href: catalogHref(catalog) },
          { label: schema, href: catalogHref(catalog, schema) },
          { label: name },
        ]}
        badges={
          <>
            <CopyButton value={full} label="Copy full name" />
            <Chip>metric view</Chip>
          </>
        }
        description={view?.comment}
        facts={
          view ? (
            [
              { label: "Owner", value: <PrincipalChip name={view.owner} /> },
              { label: "Dimensions", value: view.spec.dimensions.length },
              { label: "Measures", value: view.spec.measures.length },
              { label: "Updated", value: <RelativeTime ms={view.updated_at ?? view.created_at} /> },
              { label: "Your access", value: <YourAccess access={access} /> },
            ]
          ) : info.isPending ? (
            <Skeleton className="h-4 w-48" />
          ) : null
        }
        actions={
          view ? (
            <>
              <GatedButton allowed={manageReason === ""} reason={manageReason} icon={Trash2} onClick={() => setDeleting(true)}>
                Delete
              </GatedButton>
              <QueryAction table={full} access={access} />
            </>
          ) : null
        }
      />
      <Tabs
        aria-label="Metric view sections"
        value={tab}
        onValueChange={setTab}
        items={[
          { value: "overview", label: "Overview" },
          { value: "definition", label: "Definition" },
          { value: "permissions", label: "Permissions" },
        ]}
      >
        <TabPanel value="overview">{failure ?? (view ? <MetricViewOverview view={view} /> : <Skeleton className="h-40 w-full" />)}</TabPanel>
        <TabPanel value="definition">
          {failure ?? (view ? <DefinitionTab key={view.definition} view={view} access={access} /> : <Skeleton className="h-40 w-full" />)}
        </TabPanel>
        <TabPanel value="permissions">
          <PermissionsPanel type="table" fullName={full} owner={view?.owner} />
        </TabPanel>
      </Tabs>
      <ConfirmDialog
        open={deleting}
        onOpenChange={(open) => {
          setDeleting(open);
          if (!open) remove.reset();
        }}
        title="Delete metric view"
        description={`Deletes ${full} and its grants. Queries over it stop working; the tables it reads are not touched.`}
        confirmLabel="Delete"
        pending={remove.isPending}
        error={deleteError}
        onConfirm={() =>
          remove.mutate(undefined, {
            onSuccess: () => {
              toast({ title: `Metric view ${full} deleted.` });
              setDeleting(false);
              router.push(catalogHref(catalog, schema));
            },
          })
        }
      />
    </>
  );
}

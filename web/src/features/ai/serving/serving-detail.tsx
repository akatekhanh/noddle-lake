"use client";

import { ChevronLeft, Server, Trash2 } from "lucide-react";
import Link from "next/link";
import { useRouter } from "next/navigation";
import { useState } from "react";
import { Button, ConfirmDialog, EmptyState, PageBody, PageHeader, Skeleton, TabPanel, Tabs, useToast } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { QueryFailure } from "@/features/catalog/shared/query-state";
import { useDetailTab } from "@/features/catalog/shared/use-detail-tab";
import { ObjectPermissionsPanel } from "@/features/permissions/object";
import { useDeleteServingEndpoint, useServingEndpoint } from "../queries";
import { LevelChip, ServingStatePill } from "../shared/state";
import { EndpointEditor } from "./endpoint-editor";
import { GatewayTab } from "./gateway-tab";
import { reaches } from "./model";
import { OverviewTab } from "./overview-tab";
import { QueryTab } from "./query-tab";
import { UsageTab } from "./usage-tab";

const TABS = ["overview", "usage", "gateway", "query", "permissions"] as const;

/**
 * /w/<workspace>/serving/<name>: one serving endpoint - Overview (served
 * entities, traffic), Usage, Gateway (rate limits, logging, guardrails),
 * Query (a test box through the AI gateway) and Permissions (CAN_VIEW <
 * CAN_QUERY < CAN_MANAGE), with edit and delete for CAN_MANAGE.
 */
export function ServingDetail({ name }: { name: string }) {
  const endpoint = useServingEndpoint(name);
  const { root } = useWorkspaceRoute();
  const router = useRouter();
  const [tab, setTab] = useDetailTab(TABS, "overview");
  const [editing, setEditing] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const remove = useDeleteServingEndpoint();
  const { toast } = useToast();
  const data = endpoint.data;
  const back = (
    <Link href={`${root}/serving`} className="inline-flex items-center gap-1 text-xs text-muted hover:text-foreground">
      <ChevronLeft aria-hidden className="size-3.5" />
      Model serving
    </Link>
  );

  if (!data) {
    return (
      <PageBody>
        <PageHeader title={name} icon={Server} eyebrow={back} />
        {endpoint.error ? (
          <QueryFailure error={endpoint.error} onRetry={() => void endpoint.refetch()} what="serving endpoint" privilege="CAN_VIEW on the endpoint" />
        ) : (
          <Skeleton className="h-24 w-full" />
        )}
      </PageBody>
    );
  }

  const canManage = reaches(data.caller_level, "CAN_MANAGE");
  const canQuery = reaches(data.caller_level, "CAN_QUERY");

  return (
    <PageBody>
      <PageHeader
        title={data.name}
        icon={Server}
        eyebrow={back}
        facts={
          <>
            <ServingStatePill state={data.state} size="md" />
            <span>
              {data.config.served_entities.length} served entit{data.config.served_entities.length === 1 ? "y" : "ies"}
            </span>
            <span>Creator {data.creator}</span>
            <LevelChip level={data.caller_level} />
          </>
        }
        actions={
          canManage ? (
            <Button icon={Trash2} onClick={() => setDeleting(true)}>
              Delete
            </Button>
          ) : null
        }
      />
      <Tabs
        aria-label="Endpoint sections"
        value={tab}
        onValueChange={setTab}
        items={[
          { value: "overview", label: "Overview" },
          { value: "usage", label: "Usage" },
          { value: "gateway", label: "Gateway" },
          { value: "query", label: "Query" },
          { value: "permissions", label: "Permissions" },
        ]}
      >
        <TabPanel value="overview">
          <OverviewTab endpoint={data} canManage={canManage} onEdit={() => setEditing(true)} />
        </TabPanel>
        <TabPanel value="usage">
          <UsageTab endpoint={data} />
        </TabPanel>
        <TabPanel value="gateway">
          <GatewayTab endpoint={data} canManage={canManage} />
        </TabPanel>
        <TabPanel value="query">
          <QueryTab endpoint={data} canQuery={canQuery} />
        </TabPanel>
        <TabPanel value="permissions">
          {/* The permissions API addresses serving endpoints by id (business-spec ai.object_ids). */}
          {data.id ? (
            <ObjectPermissionsPanel objectType="serving-endpoints" objectId={data.id} objectLabel={`serving endpoint ${data.name}`} />
          ) : (
            <EmptyState kind="no-data" compact title="Permissions unavailable" description="The server did not return this endpoint's id, which the permissions API needs." />
          )}
        </TabPanel>
      </Tabs>
      <EndpointEditor open={editing} onOpenChange={setEditing} endpoint={data} />
      <ConfirmDialog
        open={deleting}
        onOpenChange={(next) => {
          if (!next) remove.reset();
          setDeleting(next);
        }}
        title="Delete serving endpoint"
        tone="destructive"
        description={
          <>
            <span className="font-medium text-ink">{data.name}</span> stops answering at once; callers get NOT_FOUND. The served models and connections stay in
            the catalog.
          </>
        }
        confirmLabel="Delete endpoint"
        pending={remove.isPending}
        error={remove.error}
        onConfirm={() =>
          remove.mutate(data.name, {
            onSuccess: () => {
              toast({ title: `Endpoint ${data.name} deleted.` });
              setDeleting(false);
              router.push(`${root}/serving`);
            },
          })
        }
      />
    </PageBody>
  );
}

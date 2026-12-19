"use client";

import { ChevronLeft, Server, Trash2 } from "lucide-react";
import Link from "next/link";
import { useRouter } from "next/navigation";
import { useState } from "react";
import { Button, ConfirmDialog, EmptyState, PageBody, PageHeader, Skeleton, TabPanel, Tabs, useToast } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { QueryFailure } from "@/features/catalog/shared/query-state";
import { useDetailTab } from "@/features/catalog/shared/use-detail-tab";
import { useUrlState } from "@/lib/url-state";
import { ObjectPermissionsPanel } from "@/features/permissions/object";
import { useDeleteServingEndpoint, useServingEndpoint } from "../queries";
import { LevelChip, ServingStatePill } from "../shared/state";
import { EndpointEditor } from "./endpoint-editor";
import { GatewayTab } from "./gateway-tab";
import { InferenceTab } from "./inference-tab";
import { reaches } from "./model";
import { OverviewTab } from "./overview-tab";
import { QueryTab } from "./query-tab";
import { traceDrawer, TracesTab } from "./traces-tab";
import { TrafficTab } from "./traffic-tab";
import { UsageTab } from "./usage-tab";

// Tab ids are URL values (?tab=); "gateway" stays the id of the rate limits
// and guardrails tab so existing links (the AI gateway page) keep working.
const TABS = ["overview", "usage", "traffic", "gateway", "inference", "traces", "query", "permissions"] as const;

/**
 * /w/<workspace>/serving/<name>: one serving endpoint - Overview (served
 * entities), Usage, Traffic & fallback, Rate limits & guardrails,
 * Inference table, Traces (span waterfalls from the traces table), Query (a
 * test box through the AI gateway) and Permissions (CAN_VIEW < CAN_QUERY <
 * CAN_MANAGE), with edit and delete for CAN_MANAGE.
 */
export function ServingDetail({ name }: { name: string }) {
  const endpoint = useServingEndpoint(name);
  const { root } = useWorkspaceRoute();
  const router = useRouter();
  const [tab, setTab] = useDetailTab(TABS, "overview");
  const { patch } = useUrlState();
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
          <QueryFailure error={endpoint.error} onRetry={() => void endpoint.refetch()} what="serving endpoint" privilege="CAN_VIEW" securable="this endpoint" />
        ) : (
          <Skeleton className="h-24 w-full" />
        )}
      </PageBody>
    );
  }

  const canManage = reaches(data.caller_level, "CAN_MANAGE");
  const canQuery = reaches(data.caller_level, "CAN_QUERY");
  const config = data.config;
  const openTrace = (traceId: string) => patch({ tab: "traces", drawer: traceDrawer(traceId) }, "push");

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
              {config.served_entities.length} served entit{config.served_entities.length === 1 ? "y" : "ies"}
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
          { value: "traffic", label: "Traffic & fallback", count: config.served_entities.length },
          { value: "gateway", label: "Rate limits & guardrails", count: config.rate_limits?.length ?? 0 },
          { value: "inference", label: "Inference table" },
          { value: "traces", label: "Traces" },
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
        <TabPanel value="traffic">
          <TrafficTab endpoint={data} canManage={canManage} />
        </TabPanel>
        <TabPanel value="gateway">
          <GatewayTab endpoint={data} canManage={canManage} />
        </TabPanel>
        <TabPanel value="inference">
          <InferenceTab endpoint={data} canManage={canManage} />
        </TabPanel>
        <TabPanel value="traces">
          <TracesTab endpoint={data} canManage={canManage} onOpenInference={() => setTab("inference")} />
        </TabPanel>
        <TabPanel value="query">
          <QueryTab endpoint={data} canQuery={canQuery} onOpenTrace={openTrace} />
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

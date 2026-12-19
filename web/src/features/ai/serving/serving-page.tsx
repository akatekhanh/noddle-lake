"use client";

import { Plus, Server } from "lucide-react";
import { useRouter } from "next/navigation";
import { useState } from "react";
import { Button, Card, DataTable, PageBody, PageHeader, Toolbar, type Column } from "@/components/kit";
import { CopyButton, FilterTiles, ListEmpty, NameCell, PrincipalChip, RelativeTime, useListShortcuts } from "@/components/patterns";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import type { ServingEndpoint, ServingState } from "@/lib/api/endpoints/ai";
import { countBy } from "@/lib/format";
import { includesText } from "@/lib/format";
import { useSession } from "@/lib/session/session-context";
import { useUrlState } from "@/lib/url-state";
import { useServingEndpoints } from "../queries";
import { LevelChip, ServingStatePill } from "../shared/state";
import { EndpointEditor } from "./endpoint-editor";
import { describeEntity, SERVING_STATES, STATE_STYLE, trafficOf } from "./model";

export function servingHref(root: string, name: string, tab?: string): string {
  return `${root}/serving/${encodeURIComponent(name)}${tab ? `?tab=${tab}` : ""}`;
}

function columns(root: string, me: string): Column<ServingEndpoint>[] {
  return [
    {
      id: "name",
      header: "Name",
      cell: (row) => (
        <NameCell
          name={<span className="break-all">{row.name}</span>}
          href={servingHref(root, row.name)}
          secondary={
            <>
              <span>created</span>
              <RelativeTime ms={row.created_at} />
            </>
          }
        />
      ),
      sortValue: (row) => row.name,
      flags: (row) => [
        ...(row.creator === me ? ["yours"] : []),
        ...(row.config.guardrails ? ["guardrails"] : []),
        ...(row.config.payload_logging ? ["payload logging"] : []),
      ],
    },
    { id: "state", header: "State", cell: (row) => <ServingStatePill state={row.state} />, sortValue: (row) => row.state },
    {
      id: "entities",
      header: "Served entities",
      flex: true,
      cell: (row) => (
        <ul className="flex flex-col gap-0.5">
          {row.config.served_entities.map((entity) => (
            <li key={entity.name} className="text-xs break-words text-foreground">
              <span className="font-mono">{describeEntity(entity)}</span>
              <span className="ml-1.5 text-muted tabular-nums">{trafficOf(row, entity.name)}%</span>
            </li>
          ))}
        </ul>
      ),
    },
    { id: "level", header: "Your access", cell: (row) => <LevelChip level={row.caller_level} />, sortValue: (row) => row.caller_level ?? "", hideBelow: "sm" },
    { id: "creator", header: "Creator", cell: (row) => <PrincipalChip name={row.creator} />, sortValue: (row) => row.creator, hideBelow: "md" },
  ];
}

/**
 * /w/<workspace>/serving: the serving endpoints the caller holds at least
 * CAN_VIEW on, filterable by state (?state=) and text (?q=); create opens
 * the endpoint editor, a name opens the endpoint's page.
 */
export function ServingPage() {
  const endpoints = useServingEndpoints();
  const { root } = useWorkspaceRoute();
  const { principal } = useSession();
  const router = useRouter();
  const { get, patch } = useUrlState();
  const [creating, setCreating] = useState(false);
  useListShortcuts({ onNew: () => setCreating(true) });
  const state = SERVING_STATES.find((s) => s === get("state")) ?? null;
  const q = get("q") ?? "";
  const rows = endpoints.data?.filter(
    (e: ServingEndpoint) =>
      (!state || e.state === state) && (q === "" || includesText(e.name, q) || e.config.served_entities.some((s) => includesText(describeEntity(s), q))),
  );
  const filtered = state !== null || q !== "";
  const counts = endpoints.data ? countBy(endpoints.data, (e) => e.state) : undefined;
  const create = (
    <Button variant="primary" icon={Plus} onClick={() => setCreating(true)} aria-keyshortcuts="n">
      Create endpoint
    </Button>
  );

  return (
    <PageBody>
      <PageHeader
        title="Model serving"
        icon={Server}
        description="Endpoints that serve catalog models or external provider models through the AI gateway in this workspace's data plane."
        actions={create}
      />
      <FilterTiles<ServingState>
        aria-label="Endpoints by state"
        value={state}
        onChange={(next) => patch({ state: next, page: null })}
        tiles={[
          { value: null, label: "Endpoints", count: endpoints.data?.length },
          ...SERVING_STATES.map((s: ServingState) => ({ value: s, label: STATE_STYLE[s].label, count: counts ? (counts[s] ?? 0) : undefined, alert: s === "UPDATE_FAILED" })),
        ]}
      />
      <Toolbar search={{ value: q, onChange: (value) => patch({ q: value || null, page: null }), placeholder: "Filter by name or model" }} />
      <Card flush>
        <DataTable
          aria-label="Serving endpoints"
          columns={columns(root, principal)}
          rows={rows}
          rowKey={(row) => row.name}
          error={endpoints.error}
          onRetry={() => void endpoints.refetch()}
          defaultSort={{ id: "name", desc: false }}
          onRowClick={(row) => router.push(servingHref(root, row.name))}
          rowActions={(row) => <CopyButton value={row.name} label={`Copy endpoint name ${row.name}`} />}
          empty={
            <ListEmpty
              filtered={filtered}
              noun="serving endpoints"
              onClear={() => patch({ q: null, state: null, page: null })}
              description="Serve a registered model version or an external model. You see endpoints you hold CAN_VIEW on."
              action={create}
            />
          }
        />
      </Card>
      <EndpointEditor open={creating} onOpenChange={setCreating} onSaved={(endpoint) => router.push(servingHref(root, endpoint.name))} />
    </PageBody>
  );
}

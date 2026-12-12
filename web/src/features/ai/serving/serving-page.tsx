"use client";

import { Plus, Server } from "lucide-react";
import Link from "next/link";
import { useRouter } from "next/navigation";
import { useState } from "react";
import { Button, Card, DataTable, EmptyState, PageBody, PageHeader, Select, Toolbar, type Column } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import type { ServingEndpoint, ServingState } from "@/lib/api/endpoints/ai";
import { includesText } from "@/lib/format";
import { useSession } from "@/lib/session/session-context";
import { useUrlState } from "@/lib/url-state";
import { useServingEndpoints } from "../queries";
import { LevelChip, ServingStatePill } from "../shared/state";
import { EndpointEditor } from "./endpoint-editor";
import { describeEntity, SERVING_STATES, STATE_STYLE, trafficOf } from "./model";

const ALL = "all";

export function servingHref(root: string, name: string, tab?: string): string {
  return `${root}/serving/${encodeURIComponent(name)}${tab ? `?tab=${tab}` : ""}`;
}

function columns(root: string, me: string): Column<ServingEndpoint>[] {
  return [
    {
      id: "name",
      header: "Name",
      cell: (row) => (
        <Link href={servingHref(root, row.name)} className="font-medium break-all text-ink hover:text-accent hover:underline">
          {row.name}
        </Link>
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
    { id: "creator", header: "Creator", cell: (row) => row.creator, sortValue: (row) => row.creator, hideBelow: "md" },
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
  const state = SERVING_STATES.find((s) => s === get("state")) ?? null;
  const q = get("q") ?? "";
  const rows = endpoints.data?.filter(
    (e: ServingEndpoint) =>
      (!state || e.state === state) && (q === "" || includesText(e.name, q) || e.config.served_entities.some((s) => includesText(describeEntity(s), q))),
  );
  const filtered = state !== null || q !== "";

  return (
    <PageBody>
      <PageHeader
        title="Model serving"
        icon={Server}
        description="Endpoints that serve catalog models or external provider models through the AI gateway in this workspace's data plane."
        actions={
          <Button variant="primary" icon={Plus} onClick={() => setCreating(true)}>
            Create endpoint
          </Button>
        }
      />
      <Toolbar search={{ value: q, onChange: (value) => patch({ q: value || null }), placeholder: "Filter by name or model" }}>
        <Select
          size="sm"
          aria-label="State"
          className="w-36"
          value={state ?? ALL}
          onValueChange={(value) => patch({ state: value === ALL ? null : value })}
          options={[{ value: ALL, label: "All states" }, ...SERVING_STATES.map((s: ServingState) => ({ value: s, label: STATE_STYLE[s].label }))]}
        />
      </Toolbar>
      <Card flush>
        <DataTable
          aria-label="Serving endpoints"
          columns={columns(root, principal)}
          rows={rows}
          rowKey={(row) => row.name}
          error={endpoints.error}
          onRetry={() => void endpoints.refetch()}
          defaultSort={{ id: "name", desc: false }}
          empty={
            filtered ? (
              <EmptyState kind="no-matches" description="No endpoint matches these filters." />
            ) : (
              <EmptyState
                kind="no-data"
                title="No serving endpoints"
                description="Serve a registered model version or an external model. You see endpoints you hold CAN_VIEW on."
                action={
                  <Button variant="primary" icon={Plus} onClick={() => setCreating(true)}>
                    Create endpoint
                  </Button>
                }
              />
            )
          }
        />
      </Card>
      <EndpointEditor open={creating} onOpenChange={setCreating} onSaved={(endpoint) => router.push(servingHref(root, endpoint.name))} />
    </PageBody>
  );
}

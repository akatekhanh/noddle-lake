"use client";

import { Cpu, Plus } from "lucide-react";
import { useRouter } from "next/navigation";
import { useState } from "react";
import { Button, Card, DataTable, EmptyState, PageBody, PageHeader, Select, TabPanel, Tabs, Toolbar } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import type { Compute, ComputeKind, ComputeState, EngineName } from "@/lib/api/endpoints/compute";
import { includesText } from "@/lib/format";
import { useSession } from "@/lib/session/session-context";
import { useUrlState } from "@/lib/url-state";
import { CreateComputeDialog } from "./create/create-compute-dialog";
import { computeColumns } from "./list/compute-columns";
import { ENGINE_LABEL, ENGINE_NAMES, KIND_PLURAL, KINDS, STATE_STYLE, STATES } from "./model";
import { useComputes } from "./queries";

const ALL = "all";

function pick<T extends string>(values: readonly T[], raw: string | null): T | null {
  return values.find((value) => value === raw) ?? null;
}

type Filters = { kind: ComputeKind | null; engine: EngineName | null; state: ComputeState | null; q: string };

function matches(compute: Compute, filters: Filters, ignoreKind = false): boolean {
  return (
    (ignoreKind || !filters.kind || compute.kind === filters.kind) &&
    (!filters.engine || compute.engine === filters.engine) &&
    (!filters.state || compute.state === filters.state) &&
    (filters.q === "" || includesText(compute.name, filters.q) || includesText(compute.owner, filters.q))
  );
}

/**
 * /w/<workspace>/compute: the computes the caller can use (workspace admins:
 * all), by kind (?kind=), engine (?engine=) and state (?state=), with start
 * and stop per row; a compute opens on its own page.
 */
export function ComputePage() {
  const computes = useComputes();
  const { root } = useWorkspaceRoute();
  const { principal } = useSession();
  const router = useRouter();
  const { get, patch } = useUrlState();
  const [creating, setCreating] = useState(false);
  const filters: Filters = {
    kind: pick(KINDS, get("kind")),
    engine: pick(ENGINE_NAMES, get("engine")),
    state: pick(STATES, get("state")),
    q: get("q") ?? "",
  };
  const columns = computeColumns(root, principal);
  const inScope = computes.data?.filter((c) => matches(c, filters, true));
  const rows = inScope?.filter((c) => matches(c, filters));
  const filtered = filters.engine !== null || filters.state !== null || filters.q !== "";
  const tab = filters.kind ?? ALL;
  const count = (kind: ComputeKind | null) => inScope?.filter((c) => !kind || c.kind === kind).length;

  const table = (
    <Card flush>
      <DataTable
        aria-label="Computes"
        columns={columns}
        rows={rows}
        rowKey={(row) => row.id}
        error={computes.error}
        onRetry={() => void computes.refetch()}
        defaultSort={{ id: "name", desc: false }}
        empty={
          filtered ? (
            <EmptyState kind="no-matches" description="No compute matches these filters." />
          ) : (
            <EmptyState
              kind="no-data"
              title={filters.kind ? `No ${KIND_PLURAL[filters.kind].toLowerCase()}` : "No compute"}
              description="Create a job pool or SQL warehouse. You see the computes you hold CAN_USE on; workspace admins see all."
              action={
                <Button variant="primary" icon={Plus} onClick={() => setCreating(true)}>
                  Create compute
                </Button>
              }
            />
          )
        }
      />
    </Card>
  );

  return (
    <PageBody>
      <PageHeader
        title="Compute"
        icon={Cpu}
        description="Job pools and SQL warehouses that run this workspace's jobs and queries. Every engine reaches tables only through the catalog."
        actions={
          <Button variant="primary" icon={Plus} onClick={() => setCreating(true)}>
            Create compute
          </Button>
        }
      />
      <Tabs
        aria-label="Compute kinds"
        value={tab}
        onValueChange={(next) => patch({ kind: next === ALL ? null : next, page: null }, "push")}
        items={[
          { value: ALL, label: "All", count: count(null) },
          ...KINDS.map((kind) => ({ value: kind, label: KIND_PLURAL[kind], count: count(kind) })),
        ]}
      >
        <Toolbar search={{ value: filters.q, onChange: (value) => patch({ q: value, page: null }), placeholder: "Filter by name or owner" }}>
          <Select
            size="sm"
            aria-label="Engine"
            className="w-36"
            value={filters.engine ?? ALL}
            onValueChange={(value) => patch({ engine: value === ALL ? null : value, page: null })}
            options={[{ value: ALL, label: "All engines" }, ...ENGINE_NAMES.map((e) => ({ value: e, label: ENGINE_LABEL[e] }))]}
          />
          <Select
            size="sm"
            aria-label="State"
            className="w-36"
            value={filters.state ?? ALL}
            onValueChange={(value) => patch({ state: value === ALL ? null : value, page: null })}
            options={[{ value: ALL, label: "All states" }, ...STATES.map((s) => ({ value: s, label: STATE_STYLE[s].label }))]}
          />
        </Toolbar>
        {[ALL, ...KINDS].map((value) => (
          <TabPanel key={value} value={value}>
            {table}
          </TabPanel>
        ))}
      </Tabs>
      <p className="mt-2 text-xs text-muted">
        Start and stop apply to managed computes and need CAN_MANAGE; an attached compute follows its own cluster&apos;s heartbeats.
      </p>
      <CreateComputeDialog open={creating} onOpenChange={setCreating} onCreated={(compute) => router.push(`${root}/compute/${compute.id}`)} />
    </PageBody>
  );
}

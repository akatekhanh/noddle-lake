"use client";

import { DatabaseZap, Plus } from "lucide-react";
import { useState } from "react";
import { Button, Card, DataTable, PageBody, PageHeader, Toolbar, type Column } from "@/components/kit";
import { CopyButton, FilterTiles, ListEmpty, NameCell, PrincipalChip, RelativeTime, useListShortcuts } from "@/components/patterns";
import { isInstanceStopped } from "@/lib/api/endpoints/oltp";
import { includesText } from "@/lib/format";
import type { DatabaseInstance } from "@/lib/api/types";
import { useUrlState } from "@/lib/url-state";
import { CreateInstanceDialog } from "./instances/create-instance-dialog";
import { InstanceSlideOver } from "./instances/instance-slide-over";
import { InstanceState } from "./instances/instance-state";
import { useInstances } from "./queries";

const columns: Column<DatabaseInstance>[] = [
  {
    id: "name",
    header: "Name",
    flex: true,
    cell: (row) => (
      <NameCell
        name={row.name}
        secondary={
          <>
            <span className="font-mono">{row.database}</span>
            {row.capacity ? <span>{row.capacity}</span> : null}
            {row.backup_retention_days ? <span>backups {row.backup_retention_days} d</span> : null}
          </>
        }
      />
    ),
    sortValue: (row) => row.name,
  },
  { id: "state", header: "State", cell: (row) => <InstanceState instance={row} />, sortValue: (row) => row.state },
  { id: "owner", header: "Owner", cell: (row) => <PrincipalChip name={row.owner} />, sortValue: (row) => row.owner, hideBelow: "sm" },
  { id: "created", header: "Created", cell: (row) => <RelativeTime ms={row.created_at} />, sortValue: (row) => row.created_at, hideBelow: "md" },
];

type View = "available" | "transitioning" | "stopped";

function viewOf(instance: DatabaseInstance): View {
  if (isInstanceStopped(instance)) return "stopped";
  return instance.state === "AVAILABLE" ? "available" : "transitioning";
}

/**
 * /w/<workspace>/oltp: database instances the caller can use, counted by
 * state (tiles filter, ?view=), filtered by name or database (?q=); detail
 * in a slide-over (?drawer=). `n` creates, `/` focuses the filter.
 */
export function DatabasesPage() {
  const instances = useInstances();
  const { get, patch } = useUrlState();
  const [creating, setCreating] = useState(false);
  useListShortcuts({ onNew: () => setCreating(true) });
  const filter = get("q") ?? "";
  const view = (["available", "transitioning", "stopped"] as const).find((v) => v === get("view")) ?? null;
  const all = instances.data;
  const rows = all?.filter((i) => (includesText(i.name, filter) || includesText(i.database ?? "", filter)) && (!view || viewOf(i) === view));
  const selected = all?.find((i) => i.name === get("drawer")) ?? null;
  const count = (v: View) => all?.filter((i) => viewOf(i) === v).length;
  const create = (
    <Button variant="primary" icon={Plus} onClick={() => setCreating(true)} aria-keyshortcuts="n">
      Create instance
    </Button>
  );

  return (
    <PageBody>
      <PageHeader
        title="Databases"
        icon={DatabaseZap}
        description="Operational Postgres kept in sync with the lake: synced tables copy lake tables in, change feeds bring Postgres changes back."
        actions={create}
      />
      <FilterTiles<View>
        aria-label="Instances by state"
        value={view}
        onChange={(next) => patch({ view: next, page: null })}
        tiles={[
          { value: null, label: "Instances", count: all?.length },
          { value: "available", label: "Available", count: count("available") },
          { value: "transitioning", label: "Provisioning or changing", count: count("transitioning") },
          { value: "stopped", label: "Stopped", count: count("stopped") },
        ]}
      />
      <Toolbar search={{ value: filter, onChange: (value) => patch({ q: value, page: null }), placeholder: "Filter by instance or database name" }} />
      <Card flush>
        <DataTable
          aria-label="Database instances"
          columns={columns}
          rows={rows}
          rowKey={(row) => row.id}
          error={instances.error}
          onRetry={() => void instances.refetch()}
          onRowClick={(row) => patch({ drawer: row.name }, "push")}
          activeKey={selected?.id ?? null}
          rowActions={(row) => <CopyButton value={row.id} label={`Copy id of ${row.name}`} />}
          defaultSort={{ id: "name", desc: false }}
          empty={
            <ListEmpty
              filtered={Boolean(filter || view)}
              noun="database instances"
              onClear={() => patch({ q: null, view: null, page: null })}
              description="Create an instance, then sync lake tables into it. You see instances you hold CAN_USE on."
              action={create}
            />
          }
        />
      </Card>
      <CreateInstanceDialog open={creating} onOpenChange={setCreating} onCreated={(instance) => patch({ drawer: instance.name }, "push")} />
      <InstanceSlideOver instance={selected} onClose={() => patch({ drawer: null, itab: null })} />
    </PageBody>
  );
}

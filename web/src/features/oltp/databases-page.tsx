"use client";

import { DatabaseZap, Plus } from "lucide-react";
import { useState } from "react";
import { Button, Card, DataTable, EmptyState, PageBody, PageHeader, Toolbar, type Column } from "@/components/kit";
import { formatTimestamp, includesText } from "@/lib/format";
import type { DatabaseInstance } from "@/lib/api/types";
import { useUrlState } from "@/lib/url-state";
import { CreateInstanceDialog } from "./instances/create-instance-dialog";
import { InstanceSlideOver } from "./instances/instance-slide-over";
import { InstanceState } from "./instances/instance-state";
import { useInstances } from "./queries";

const columns: Column<DatabaseInstance>[] = [
  { id: "name", header: "Name", flex: true, cell: (row) => <span className="font-medium break-words text-ink">{row.name}</span>, sortValue: (row) => row.name },
  { id: "state", header: "State", cell: (row) => <InstanceState instance={row} />, sortValue: (row) => row.state },
  { id: "owner", header: "Owner", cell: (row) => row.owner, sortValue: (row) => row.owner, hideBelow: "sm" },
  { id: "database", header: "Database", cell: (row) => <span className="font-mono text-xs">{row.database}</span>, hideBelow: "md" },
  { id: "created", header: "Created", numeric: true, cell: (row) => formatTimestamp(row.created_at), sortValue: (row) => row.created_at, hideBelow: "md" },
];

/** /w/<workspace>/oltp: database instances the caller can use; detail in a slide-over. */
export function DatabasesPage() {
  const instances = useInstances();
  const { get, patch } = useUrlState();
  const [creating, setCreating] = useState(false);
  const filter = get("q") ?? "";
  const rows = instances.data?.filter((i) => includesText(i.name, filter));
  const selected = instances.data?.find((i) => i.name === get("drawer")) ?? null;
  const create = (
    <Button variant="primary" icon={Plus} onClick={() => setCreating(true)}>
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
      <Toolbar search={{ value: filter, onChange: (value) => patch({ q: value, page: null }), placeholder: "Filter instances" }} />
      <Card flush>
        <DataTable
          aria-label="Database instances"
          columns={columns}
          rows={rows}
          rowKey={(row) => row.id}
          error={instances.error}
          onRetry={() => void instances.refetch()}
          onRowClick={(row) => patch({ drawer: row.name }, "push")}
          defaultSort={{ id: "name", desc: false }}
          empty={
            filter ? (
              <EmptyState kind="no-matches" description={`No instance name contains "${filter}".`} />
            ) : (
              <EmptyState
                kind="no-data"
                title="No database instances"
                description="Create an instance, then sync lake tables into it. You see instances you hold CAN_USE on."
              />
            )
          }
        />
      </Card>
      <CreateInstanceDialog open={creating} onOpenChange={setCreating} onCreated={(instance) => patch({ drawer: instance.name }, "push")} />
      <InstanceSlideOver instance={selected} onClose={() => patch({ drawer: null, itab: null })} />
    </PageBody>
  );
}

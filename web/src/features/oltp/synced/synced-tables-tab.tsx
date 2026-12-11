"use client";

import { Plus, RefreshCw } from "lucide-react";
import { useState } from "react";
import { Button, Card, Chip, DataTable, EmptyState, useToast, type Column } from "@/components/kit";
import type { DatabaseInstance, SyncedTable } from "@/lib/api/types";
import { useRefreshSyncedTable, useSyncedTables } from "../queries";
import { CreateSyncedTableDialog } from "./create-synced-table-dialog";
import { DeleteSyncedTableDialog } from "./delete-synced-table-dialog";
import { SyncState } from "./sync-state";

/** Lake tables copied into the instance; create, refresh (triggered) and delete. */
export function SyncedTablesTab({ instance }: { instance: DatabaseInstance }) {
  const tables = useSyncedTables(instance.name);
  const refresh = useRefreshSyncedTable(instance.name);
  const { toast } = useToast();
  const [creating, setCreating] = useState(false);
  const [deleting, setDeleting] = useState<SyncedTable | null>(null);
  const available = instance.state === "AVAILABLE";

  const columns: Column<SyncedTable>[] = [
    {
      id: "target",
      header: "Postgres table",
      flex: true,
      cell: (row) => (
        <div className="flex flex-col gap-0.5">
          <span className="font-mono text-xs font-medium break-all text-ink">{row.target_table}</span>
          <span className="text-[11px] break-all text-muted">from {row.source_table}</span>
        </div>
      ),
      sortValue: (row) => row.target_table,
    },
    { id: "mode", header: "Mode", cell: (row) => <Chip>{row.mode.toLowerCase()}</Chip>, sortValue: (row) => row.mode, hideBelow: "sm" },
    { id: "state", header: "State", cell: (row) => <SyncState instance={instance.name} table={row} /> },
    {
      id: "actions",
      header: "",
      cell: (row) => (
        <div className="flex justify-end gap-1">
          {row.mode === "TRIGGERED" ? (
            <Button
              size="sm"
              variant="ghost"
              icon={RefreshCw}
              aria-label={`Refresh ${row.target_table}`}
              loading={refresh.isPending && refresh.variables === row.id}
              onClick={() =>
                refresh.mutate(row.id, {
                  onSuccess: () => toast({ title: `Refresh of ${row.target_table} queued.` }),
                  onError: (error) => toast({ title: "Refresh refused", description: error.message, tone: "error" }),
                })
              }
            >
              Refresh
            </Button>
          ) : null}
          <Button size="sm" variant="ghost" aria-label={`Delete ${row.target_table}`} onClick={() => setDeleting(row)}>
            Delete
          </Button>
        </div>
      ),
    },
  ];

  return (
    <Card
      title="Synced tables"
      description="Lake tables copied into Postgres at a pinned snapshot. Creating one needs MANAGE on the lake table and CAN_MANAGE here."
      actions={
        <Button size="sm" variant="primary" icon={Plus} disabled={!available} onClick={() => setCreating(true)}>
          Create synced table
        </Button>
      }
      flush
    >
      <DataTable
        aria-label={`Synced tables of ${instance.name}`}
        urlPrefix="st_"
        columns={columns}
        rows={tables.data}
        rowKey={(row) => row.id}
        error={tables.error}
        onRetry={() => void tables.refetch()}
        defaultSort={{ id: "target", desc: false }}
        empty={
          <EmptyState
            kind="no-data"
            compact
            title="No synced tables"
            description={available ? "Copy a lake table into this instance." : "Synced tables can be created once the instance is available."}
          />
        }
      />
      <CreateSyncedTableDialog instance={instance.name} open={creating} onOpenChange={setCreating} />
      <DeleteSyncedTableDialog instance={instance.name} table={deleting} onClose={() => setDeleting(null)} />
    </Card>
  );
}

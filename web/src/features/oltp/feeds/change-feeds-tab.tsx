"use client";

import { Plus, RefreshCw } from "lucide-react";
import { useState } from "react";
import { Button, Card, DataTable, EmptyState, useToast, type Column } from "@/components/kit";
import type { ChangeFeed, DatabaseInstance } from "@/lib/api/types";
import { useChangeFeeds, useRefreshChangeFeed } from "../queries";
import { CreateChangeFeedDialog } from "./create-change-feed-dialog";
import { DeleteChangeFeedDialog } from "./delete-change-feed-dialog";
import { FeedState } from "./feed-state";

/** Postgres tables feeding lake tables; create, refresh (apply pending changes) and delete. */
export function ChangeFeedsTab({ instance }: { instance: DatabaseInstance }) {
  const feeds = useChangeFeeds(instance.name);
  const refresh = useRefreshChangeFeed(instance.name);
  const { toast } = useToast();
  const [creating, setCreating] = useState(false);
  const [deleting, setDeleting] = useState<ChangeFeed | null>(null);
  const available = instance.state === "AVAILABLE";

  const columns: Column<ChangeFeed>[] = [
    {
      id: "source",
      header: "Source",
      flex: true,
      cell: (row) => (
        <div className="flex flex-col gap-0.5">
          <span className="font-mono text-xs font-medium break-all text-ink">{row.source_table}</span>
          <span className="text-[11px] break-all text-muted">into {row.target_table}</span>
          <span className="text-[11px] break-all text-muted">slot {row.slot_name}</span>
        </div>
      ),
      sortValue: (row) => row.source_table,
    },
    { id: "state", header: "State", cell: (row) => <FeedState instance={instance.name} feed={row} /> },
    {
      id: "actions",
      header: "",
      cell: (row) => (
        <div className="flex justify-end gap-1">
          <Button
            size="sm"
            variant="ghost"
            icon={RefreshCw}
            aria-label={`Refresh ${row.source_table}`}
            loading={refresh.isPending && refresh.variables === row.id}
            onClick={() =>
              refresh.mutate(row.id, {
                onSuccess: () => toast({ title: `Run of ${row.source_table} queued.` }),
                onError: (error) => toast({ title: "Refresh refused", description: error.message, tone: "error" }),
              })
            }
          >
            Refresh
          </Button>
          <Button size="sm" variant="ghost" aria-label={`Delete ${row.source_table}`} onClick={() => setDeleting(row)}>
            Delete
          </Button>
        </div>
      ),
    },
  ];

  return (
    <Card
      title="Change feeds"
      description="Inserts, updates and deletes of Postgres tables applied to lake tables. A refresh applies everything committed since the last applied LSN."
      actions={
        <Button size="sm" variant="primary" icon={Plus} disabled={!available} onClick={() => setCreating(true)}>
          Create change feed
        </Button>
      }
      flush
    >
      <DataTable
        aria-label={`Change feeds of ${instance.name}`}
        urlPrefix="cf_"
        columns={columns}
        rows={feeds.data}
        rowKey={(row) => row.id}
        error={feeds.error}
        onRetry={() => void feeds.refetch()}
        defaultSort={{ id: "source", desc: false }}
        empty={
          <EmptyState
            kind="no-data"
            compact
            title="No change feeds"
            description={available ? "Feed a Postgres table with a primary key into a lake table." : "Change feeds can be created once the instance is available."}
          />
        }
      />
      <CreateChangeFeedDialog instance={instance.name} open={creating} onOpenChange={setCreating} />
      <DeleteChangeFeedDialog instance={instance.name} feed={deleting} onClose={() => setDeleting(null)} />
    </Card>
  );
}

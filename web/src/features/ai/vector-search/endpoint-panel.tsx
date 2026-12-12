"use client";

import { Plus, Trash2 } from "lucide-react";
import { useState } from "react";
import { Button, Card, ConfirmDialog, DataTable, EmptyState, SlideOver, useToast, type Column } from "@/components/kit";
import { FactsCard } from "@/features/catalog/objects/facts";
import { ObjectPermissionsPanel } from "@/features/permissions/object";
import type { VectorIndex, VectorSearchEndpoint } from "@/lib/api/endpoints/ai";
import { formatCount } from "@/lib/format";
import { useDeleteVectorEndpoint, useEndpointIndexes } from "../queries";
import { IndexStatusPill, VectorEndpointStatePill } from "../shared/state";

type Props = {
  name: string;
  endpoint: VectorSearchEndpoint | undefined;
  onClose: () => void;
  onCreateIndex: () => void;
  onOpenIndex: (name: string) => void;
};

function indexColumns(open: (name: string) => void): Column<VectorIndex>[] {
  return [
    {
      id: "name",
      header: "Index",
      cell: (row) => (
        <button type="button" className="text-left font-mono text-xs break-all text-ink hover:text-accent hover:underline" onClick={() => open(row.name)}>
          {row.name}
        </button>
      ),
      sortValue: (row) => row.name,
    },
    { id: "status", header: "Status", cell: (row) => <IndexStatusPill status={row.status} />, sortValue: (row) => row.status },
    { id: "rows", header: "Rows", numeric: true, cell: (row) => formatCount(row.indexed_rows ?? 0), sortValue: (row) => row.indexed_rows ?? 0, hideBelow: "sm" },
    { id: "source", header: "Source table", flex: true, cell: (row) => <span className="font-mono text-xs break-all">{row.source_table}</span>, hideBelow: "md" },
  ];
}

/**
 * One vector search endpoint (?endpoint=): state and index count, its
 * indexes, create index (CAN_USE), permissions (CAN_USE < CAN_MANAGE) and
 * delete with its indexes (CAN_MANAGE).
 */
export function EndpointPanel({ name, endpoint, onClose, onCreateIndex, onOpenIndex }: Props) {
  const [deleting, setDeleting] = useState(false);
  const remove = useDeleteVectorEndpoint();
  const { toast } = useToast();
  const indexes = useEndpointIndexes(name);
  const canManage = endpoint?.caller_level === "CAN_MANAGE";

  return (
    <SlideOver
      open
      onOpenChange={(open) => !open && onClose()}
      title={name}
      subtitle="Vector search endpoint"
      expandable
      actions={
        canManage ? (
          <Button size="sm" variant="ghost" icon={Trash2} onClick={() => setDeleting(true)}>
            Delete
          </Button>
        ) : null
      }
    >
      <div className="flex flex-col gap-4">
        <FactsCard
          facts={[
            { label: "State", value: endpoint ? <VectorEndpointStatePill state={endpoint.state} /> : "-" },
            { label: "Indexes", value: formatCount(endpoint?.index_count ?? 0) },
            { label: "Creator", value: endpoint?.creator ?? "-" },
            { label: "Your access", value: endpoint?.caller_level ?? "-" },
          ]}
        />
        <Card
          title="Indexes"
          description="Indexes on this endpoint that you can read (SELECT). Each is a catalog object (catalog.schema.index)."
          actions={
            <Button size="sm" variant="primary" icon={Plus} onClick={onCreateIndex}>
              Create index
            </Button>
          }
          flush
        >
          <DataTable
            aria-label={`Indexes on ${name}`}
            urlPrefix="vi_"
            columns={indexColumns(onOpenIndex)}
            rows={indexes.data}
            rowKey={(row) => row.name}
            error={indexes.error}
            onRetry={() => void indexes.refetch()}
            defaultSort={{ id: "name", desc: false }}
            empty={<EmptyState kind="no-data" compact title="No indexes" description="Create an index from a catalog table; it syncs from the table's snapshots." />}
          />
        </Card>
        {/* The permissions API addresses vector search endpoints by id (business-spec ai.object_ids). */}
        {endpoint?.id ? <ObjectPermissionsPanel objectType="vector-search-endpoints" objectId={endpoint.id} objectLabel={`vector search endpoint ${name}`} /> : null}
      </div>
      <ConfirmDialog
        open={deleting}
        onOpenChange={(next) => {
          if (!next) remove.reset();
          setDeleting(next);
        }}
        title="Delete vector search endpoint"
        tone="destructive"
        description={
          <>
            <span className="font-medium text-ink">{name}</span> is deleted with its {formatCount(endpoint?.index_count ?? 0)} indexes. Source tables stay.
          </>
        }
        confirmLabel="Delete endpoint"
        pending={remove.isPending}
        error={remove.error}
        onConfirm={() =>
          remove.mutate(name, {
            onSuccess: () => {
              toast({ title: `Endpoint ${name} deleted.` });
              setDeleting(false);
              onClose();
            },
          })
        }
      />
    </SlideOver>
  );
}

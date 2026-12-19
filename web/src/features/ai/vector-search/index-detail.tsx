"use client";

import { ChevronLeft, RefreshCw, Search, Trash2 } from "lucide-react";
import Link from "next/link";
import { useRouter } from "next/navigation";
import { useState } from "react";
import { Button, ConfirmDialog, ErrorBanner, PageBody, PageHeader, Skeleton, useToast } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { FactsCard } from "@/features/catalog/objects/facts";
import { QueryFailure } from "@/features/catalog/shared/query-state";
import { useCatalogHref } from "@/features/catalog/use-catalog-href";
import { formatCount } from "@/lib/format";
import { useDeleteVectorIndex, useSyncVectorIndex, useVectorIndex } from "../queries";
import { IndexStatusPill } from "../shared/state";
import { IndexQuery } from "./index-query";

/**
 * /w/<workspace>/vector-search/indexes/<catalog.schema.index>: status, rows,
 * last synced snapshot, Sync now and delete (MANAGE on the index), and a
 * similarity query box.
 */
export function IndexDetail({ name }: { name: string }) {
  const index = useVectorIndex(name);
  const { root } = useWorkspaceRoute();
  const catalogHref = useCatalogHref();
  const router = useRouter();
  const sync = useSyncVectorIndex();
  const remove = useDeleteVectorIndex();
  const [deleting, setDeleting] = useState(false);
  const { toast } = useToast();
  const data = index.data;
  const back = (
    <Link href={`${root}/vector-search`} className="inline-flex items-center gap-1 text-xs text-muted hover:text-foreground">
      <ChevronLeft aria-hidden className="size-3.5" />
      Vector search
    </Link>
  );

  if (!data) {
    return (
      <PageBody>
        <PageHeader title={name} icon={Search} eyebrow={back} />
        {index.error ? (
          <QueryFailure error={index.error} onRetry={() => void index.refetch()} what="vector index" privilege="SELECT" securable="this index" />
        ) : (
          <Skeleton className="h-24 w-full" />
        )}
      </PageBody>
    );
  }

  const [catalog, schema, table] = data.source_table.split(".");
  const busy = data.status === "SYNCING" || data.status === "PROVISIONING";

  return (
    <PageBody>
      <PageHeader
        title={data.name}
        icon={Search}
        eyebrow={back}
        facts={
          <>
            <IndexStatusPill status={data.status} size="md" />
            <span>Endpoint {data.endpoint_name}</span>
            <span>{formatCount(data.indexed_rows ?? 0)} rows</span>
          </>
        }
        actions={
          <>
            <Button
              icon={RefreshCw}
              loading={sync.isPending}
              disabled={busy}
              onClick={() => sync.mutate(data.name, { onSuccess: () => toast({ title: `Sync of ${data.name} queued.` }) })}
            >
              Sync now
            </Button>
            <Button icon={Trash2} onClick={() => setDeleting(true)}>
              Delete
            </Button>
          </>
        }
      />
      {sync.error ? (
        <div className="mb-3">
          <ErrorBanner error={sync.error} />
        </div>
      ) : null}
      <div className="flex flex-col gap-4">
        <FactsCard
          facts={[
            {
              label: "Source table",
              value:
                catalog && schema && table ? (
                  <Link href={catalogHref(catalog, schema, table)} className="font-mono text-xs text-ink hover:text-accent hover:underline">
                    {data.source_table}
                  </Link>
                ) : (
                  data.source_table
                ),
            },
            { label: "Primary key", value: data.primary_key ?? "-", mono: true },
            { label: "Indexed rows", value: formatCount(data.indexed_rows ?? 0) },
            { label: "Last synced snapshot", value: data.last_synced_snapshot ?? "not synced yet", mono: data.last_synced_snapshot !== null },
          ]}
        />
        <IndexQuery index={data} />
      </div>
      <ConfirmDialog
        open={deleting}
        onOpenChange={(next) => {
          if (!next) remove.reset();
          setDeleting(next);
        }}
        title="Delete vector index"
        tone="destructive"
        description={
          <>
            <span className="font-medium text-ink">{data.name}</span> is deleted; its source table stays. Needs MANAGE on the index.
          </>
        }
        confirmLabel="Delete index"
        pending={remove.isPending}
        error={remove.error}
        onConfirm={() =>
          remove.mutate(data.name, {
            onSuccess: () => {
              toast({ title: `Index ${data.name} deleted.` });
              setDeleting(false);
              router.push(`${root}/vector-search`);
            },
          })
        }
      />
    </PageBody>
  );
}

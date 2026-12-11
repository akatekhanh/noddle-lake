"use client";

import { Plus } from "lucide-react";
import { useState } from "react";
import { Button, EmptyState, ErrorBanner, Skeleton } from "@/components/kit";
import type { Mart } from "@/lib/api/types";
import { useMarts } from "../queries";
import { CreateMartDialog } from "./create-mart-dialog";
import { MartItem } from "./mart-item";

/** Left pane: the workspace's marts whose source table the caller may SELECT. */
export function MartsPane({ onQuery }: { onQuery: (mart: Mart) => void }) {
  const marts = useMarts();
  const [creating, setCreating] = useState(false);
  return (
    <section aria-label="Marts" className="flex flex-col">
      <div className="flex items-center justify-between gap-2 border-b border-parchment px-3 py-2">
        <h2 className="text-[13px] font-semibold text-ink">Marts</h2>
        <Button size="sm" icon={Plus} onClick={() => setCreating(true)}>
          Create mart
        </Button>
      </div>
      {marts.isPending ? (
        <div className="flex flex-col gap-2 p-3">
          <Skeleton className="h-4 w-2/3" />
          <Skeleton className="h-4 w-1/2" />
        </div>
      ) : marts.error ? (
        <div className="p-3">
          <ErrorBanner error={marts.error} onRetry={() => void marts.refetch()} />
        </div>
      ) : marts.data.length === 0 ? (
        <EmptyState
          kind="no-data"
          compact
          title="No marts"
          description="A mart is a copy of a lake table in the serving engine. You see marts whose source table you may SELECT."
        />
      ) : (
        <ul>
          {marts.data.map((mart) => (
            <MartItem key={mart.id} mart={mart} onQuery={onQuery} />
          ))}
        </ul>
      )}
      <CreateMartDialog open={creating} onOpenChange={setCreating} />
    </section>
  );
}

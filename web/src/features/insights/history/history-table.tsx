"use client";

import { Button, Card, DataTable, EmptyState, StatusPill, type Column } from "@/components/kit";
import type { QueryHistoryEntry } from "@/lib/api/endpoints/insights";
import { PrincipalChip, RelativeTime } from "@/components/patterns";
import { formatDuration } from "@/lib/format";
import { SOURCE_LABEL, type View } from "../model";
import type { useQueryHistory } from "../queries";

const columns: Column<QueryHistoryEntry>[] = [
  {
    id: "statement",
    header: "Statement",
    flex: true,
    cell: (row) => (
      <div className="flex flex-col gap-0.5">
        <span className="font-mono text-xs font-medium text-ink">{row.statement_kind ?? "Statement"}</span>
        <span className="text-[11px] break-all text-muted">{row.tables?.length ? row.tables.join(", ") : "no tables"}</span>
      </div>
    ),
    flags: (row) => [...(row.source ? [SOURCE_LABEL[row.source]] : []), ...(row.error_class ? [row.error_class] : [])],
    sortValue: (row) => row.statement_kind ?? "",
  },
  { id: "principal", header: "Principal", cell: (row) => <PrincipalChip name={row.principal} />, sortValue: (row) => row.principal, hideBelow: "sm" },
  { id: "compute", header: "Compute", cell: (row) => row.compute_name ?? row.compute_id, sortValue: (row) => row.compute_name ?? "", hideBelow: "md" },
  {
    id: "status",
    header: "Status",
    // On phones the duration sits under the pill: three columns fit 390 px, four do not.
    cell: (row) => (
      <div className="flex flex-col items-start gap-0.5">
        <StatusPill status={row.status} />
        <span className="text-[11px] text-muted tabular-nums sm:hidden">{formatDuration(row.duration_ms)}</span>
      </div>
    ),
    sortValue: (row) => row.status,
  },
  { id: "started", header: "Started", align: "right", cell: (row) => <RelativeTime ms={row.started_at} />, sortValue: (row) => row.started_at, hideBelow: "sm" },
  { id: "duration", header: "Duration", numeric: true, cell: (row) => formatDuration(row.duration_ms), sortValue: (row) => row.duration_ms ?? -1, hideBelow: "sm" },
];

const EMPTY: Record<Exclude<View, "health">, { title: string; description: string }> = {
  history: { title: "No queries", description: "No statement matches these filters. You see your own queries, and everyone's on computes you hold CAN_MONITOR on." },
  slow: { title: "No slow queries", description: "No statement in this range took longer than the minimum duration." },
  failed: { title: "No failed queries", description: "No statement failed in this range." },
};

type Props = {
  view: Exclude<View, "health">;
  history: ReturnType<typeof useQueryHistory>;
  filtered: boolean;
  onOpen: (entry: QueryHistoryEntry) => void;
  /** Statement open in the slide-over (highlighted). */
  activeId?: string | null;
};

/** Query history (M1 only: never the text), newest first, with older pages on demand. */
export function HistoryTable({ view, history, filtered, onOpen, activeId = null }: Props) {
  const rows = history.data?.pages.flatMap((page) => page.entries);
  const empty = EMPTY[view];
  return (
    <Card flush footer={history.hasNextPage ? <LoadMore loading={history.isFetchingNextPage} onClick={() => void history.fetchNextPage()} /> : undefined}>
      <DataTable
        aria-label="Query history"
        urlPrefix={`${view}_`}
        columns={columns}
        rows={rows}
        rowKey={(row) => row.statement_id}
        error={history.error}
        onRetry={() => void history.refetch()}
        onRowClick={onOpen}
        activeKey={activeId}
        density="compact"
        defaultSort={view === "slow" ? { id: "duration", desc: true } : { id: "started", desc: true }}
        empty={<EmptyState kind={filtered ? "no-matches" : "no-data"} title={empty.title} description={empty.description} />}
      />
    </Card>
  );
}

function LoadMore({ loading, onClick }: { loading: boolean; onClick: () => void }) {
  return (
    <div className="flex justify-center">
      <Button size="sm" loading={loading} onClick={onClick}>
        Load older queries
      </Button>
    </div>
  );
}

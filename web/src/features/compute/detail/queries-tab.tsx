"use client";

import Link from "next/link";
import { useRouter } from "next/navigation";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { HistoryTable } from "@/features/insights/history/history-table";
import { useQueryHistory } from "@/features/insights/queries";
import type { Compute } from "@/lib/api/endpoints/compute";

/**
 * Recent statements on this compute (listQueryHistory by compute_id, M1
 * only). The caller sees their own statements, and everyone's with
 * CAN_MONITOR; a row opens it in Query insights.
 */
export function QueriesTab({ compute }: { compute: Compute }) {
  const { root } = useWorkspaceRoute();
  const router = useRouter();
  const history = useQueryHistory({ compute_id: compute.id });
  const insights = `${root}/insights?compute=${encodeURIComponent(compute.id)}`;
  return (
    <div className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-muted">
        <span>Newest statements first. Text and profiles stay in the data plane; open a statement in Query insights to see them.</span>
        <Link href={insights} className="font-medium text-accent hover:underline">
          Open in Query insights
        </Link>
      </div>
      <HistoryTable
        view="history"
        history={history}
        filtered={false}
        onOpen={(entry) => router.push(`${insights}&drawer=${encodeURIComponent(entry.statement_id)}`)}
      />
    </div>
  );
}

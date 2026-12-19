"use client";

import { Skeleton } from "@/components/kit";
import type { ColumnInfo } from "@/lib/api/types";
import { useTablePolicies } from "../queries";
import { QueryFailure } from "../shared/query-state";
import { useDrawer } from "../shared/use-detail-tab";
import { ColumnMasksCard } from "./column-masks-card";
import { PolicyEditor, type EditorTarget } from "./policy-editor";
import { RowFilterCard } from "./row-filter-card";

type Props = { table: string; columns: ColumnInfo[] | undefined; owner?: string };

/** Row filter and column masks; reading or changing them needs MANAGE on the table. */
export function PoliciesPanel({ table, columns, owner }: Props) {
  const policies = useTablePolicies(table);
  const { drawer, open, close } = useDrawer();
  const target = parseDrawer(drawer);

  if (policies.isError) {
    return (
      <QueryFailure
        error={policies.error}
        onRetry={() => void policies.refetch()}
        what="table's policies"
        privilege="MANAGE"
        securable={table}
        type="table"
        owner={owner}
      />
    );
  }
  if (!policies.data) return <Skeleton className="h-40 w-full" />;

  return (
    <div className="flex flex-col gap-4">
      <p className="text-xs text-muted">
        Policies apply to every query on this table, including yours. Nobody is exempt by role; write exemptions into the expression with
        is_account_group_member().
      </p>
      <RowFilterCard table={table} rowFilter={policies.data.row_filter} onEdit={() => open("row-filter")} />
      <ColumnMasksCard
        table={table}
        masks={policies.data.column_masks}
        columns={columns}
        onAdd={() => open("mask-new")}
        onEdit={(column) => open(`mask:${column}`)}
      />
      <PolicyEditor
        target={target}
        onClose={close}
        table={table}
        policies={policies.data}
        columns={columns}
      />
    </div>
  );
}

function parseDrawer(drawer: string | null): EditorTarget | null {
  if (drawer === "row-filter") return { kind: "row-filter" };
  if (drawer === "mask-new") return { kind: "mask", column: null };
  if (drawer?.startsWith("mask:")) return { kind: "mask", column: drawer.slice(5) };
  return null;
}

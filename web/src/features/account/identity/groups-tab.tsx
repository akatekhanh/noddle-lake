"use client";

import { Avatar, Card, DataTable, EmptyState, Toolbar, type Column } from "@/components/kit";
import { CopyButton } from "@/components/patterns";
import { formatCount, includesText } from "@/lib/format";
import { useGroups } from "@/lib/api/queries";
import type { ScimGroup } from "@/lib/api/types";
import { useUrlState } from "@/lib/url-state";
import { AccountAdminChip } from "./account-admin";
import { GroupSlideOver } from "./group-slide-over";

const columns: Column<ScimGroup>[] = [
  {
    id: "name",
    header: "Group",
    flex: true,
    cell: (row) => (
      <span className="flex items-start gap-2">
        <Avatar name={row.displayName} kind="group" size="md" />
        <span className="flex min-w-0 flex-col items-start gap-1">
          <span className="font-medium break-words text-ink">{row.displayName}</span>
          {row.members.length > 0 ? (
            <span className="text-[11px] break-words text-muted">
              {row.members
                .slice(0, 4)
                .map((m) => m.display ?? m.value)
                .join(", ")}
              {row.members.length > 4 ? ` and ${row.members.length - 4} more` : ""}
            </span>
          ) : null}
          <AccountAdminChip identity={row} />
        </span>
      </span>
    ),
    sortValue: (row) => row.displayName.toLowerCase(),
  },
  { id: "members", header: "Members", numeric: true, cell: (row) => formatCount(row.members.length), sortValue: (row) => row.members.length },
];

/** Account groups (SCIM); one opens in a slide-over (?drawer=<id>) with members and roles. */
export function GroupsTab() {
  const groups = useGroups();
  const { get, patch } = useUrlState();
  const filter = get("q") ?? "";
  const rows = groups.data?.filter((g) => includesText(g.displayName, filter));
  return (
    <>
      <Toolbar search={{ value: filter, onChange: (value) => patch({ q: value, page: null }), placeholder: "Filter groups" }} />
      <Card flush>
        <DataTable
          aria-label="Groups"
          columns={columns}
          rows={rows}
          rowKey={(row) => row.id}
          error={groups.error}
          onRetry={() => void groups.refetch()}
          onRowClick={(row) => patch({ drawer: row.id }, "push")}
          activeKey={get("drawer")}
          rowActions={(row) => <CopyButton value={row.id} label={`Copy id of ${row.displayName}`} />}
          defaultSort={{ id: "name", desc: false }}
          empty={
            filter ? (
              <EmptyState kind="no-matches" description={`No group name contains "${filter}".`} />
            ) : (
              <EmptyState kind="no-data" title="No groups" description="Create a group to grant to many users at once." />
            )
          }
        />
      </Card>
      <GroupSlideOver groupId={get("drawer")} onClose={() => patch({ drawer: null })} />
    </>
  );
}

"use client";

import { Plus, Users } from "lucide-react";
import { useState } from "react";
import { Button, Card, DataTable, EmptyState, PageBody, PageHeader, Toolbar, type Column } from "@/components/kit";
import { formatCount, includesText } from "@/lib/format";
import { useGroups } from "@/lib/api/queries";
import type { ScimGroup } from "@/lib/api/types";
import { useUrlState } from "@/lib/url-state";
import { CreateGroupDialog } from "./create-group-dialog";
import { GroupSlideOver } from "./group-slide-over";

const columns: Column<ScimGroup>[] = [
  {
    id: "name",
    header: "Group",
    flex: true,
    cell: (row) => <span className="font-medium break-words text-ink">{row.displayName}</span>,
    sortValue: (row) => row.displayName.toLowerCase(),
  },
  { id: "members", header: "Members", numeric: true, cell: (row) => formatCount(row.members.length), sortValue: (row) => row.members.length },
];

/** /account/identity: account groups (SCIM) and their members. */
export function IdentityPage() {
  const groups = useGroups();
  const { get, patch } = useUrlState();
  const [creating, setCreating] = useState(false);
  const filter = get("q") ?? "";
  const rows = groups.data?.filter((g) => includesText(g.displayName, filter));

  return (
    <PageBody>
      <PageHeader
        title="Identity"
        icon={Users}
        description="Account groups. Grants, workspace memberships and instance permissions given to a group apply to its members; membership is read from here, never from token claims."
        actions={
          <Button variant="primary" icon={Plus} onClick={() => setCreating(true)}>
            Create group
          </Button>
        }
      />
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
      <CreateGroupDialog open={creating} onOpenChange={setCreating} onCreated={(group) => patch({ drawer: group.id }, "push")} />
      <GroupSlideOver groupId={get("drawer")} onClose={() => patch({ drawer: null })} />
    </PageBody>
  );
}

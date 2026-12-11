"use client";

import { Trash2 } from "lucide-react";
import { useState } from "react";
import { Button, Card, ErrorBanner, Skeleton, SlideOver } from "@/components/kit";
import { formatCount } from "@/lib/format";
import { useGroup } from "../queries";
import { AddGroupMemberForm } from "./add-group-member-form";
import { DeleteGroupDialog } from "./delete-group-dialog";
import { GroupMembersTable } from "./group-members-table";

type Props = { groupId: string | null; onClose: () => void };

/** One group: its members (add, remove) and delete. */
export function GroupSlideOver({ groupId, onClose }: Props) {
  const group = useGroup(groupId);
  const [deleting, setDeleting] = useState(false);
  const data = group.data;
  return (
    <SlideOver
      open={groupId !== null}
      onOpenChange={(open) => !open && onClose()}
      title={data?.displayName ?? "Group"}
      subtitle={data ? `${formatCount(data.members.length)} member${data.members.length === 1 ? "" : "s"}` : undefined}
      actions={
        data ? (
          <Button size="sm" variant="ghost" icon={Trash2} onClick={() => setDeleting(true)}>
            Delete
          </Button>
        ) : null
      }
      expandable
    >
      {group.isError ? (
        <ErrorBanner error={group.error} onRetry={() => void group.refetch()} />
      ) : !data ? (
        <Skeleton className="h-40 w-full" />
      ) : (
        <div className="flex flex-col gap-3">
          <Card title="Add a member">
            <AddGroupMemberForm groupId={data.id} groupName={data.displayName} />
          </Card>
          <Card title="Members" flush>
            <GroupMembersTable groupId={data.id} groupName={data.displayName} members={data.members} />
          </Card>
        </div>
      )}
      <DeleteGroupDialog group={data ?? null} open={deleting} onOpenChange={setDeleting} onDeleted={onClose} />
    </SlideOver>
  );
}

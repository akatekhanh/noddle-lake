"use client";

import { Trash2 } from "lucide-react";
import { useState } from "react";
import { Button, Card, ErrorBanner, Skeleton, SlideOver, TabPanel, Tabs, useToast } from "@/components/kit";
import { contract } from "@/generated/contract";
import { ruleSetName } from "@/lib/api/endpoints/identity-objects";
import { formatCount } from "@/lib/format";
import { useAccountSummary, useGroup, useSetGroupAccountAdmin } from "../queries";
import { AccountAdminChip, AccountAdminDialog, accountAdminActionLabel, holdsAccountAdmin } from "./account-admin";
import { AddGroupMemberForm } from "./add-group-member-form";
import { DeleteGroupDialog } from "./delete-group-dialog";
import { GroupMembersTable } from "./group-members-table";
import { RuleSetRoles } from "./rule-set-roles";

type Props = { groupId: string | null; onClose: () => void };

/** One group: its members (add, remove), its roles (GROUP_MANAGER, GROUP_ASSUMER), account admin and delete. */
export function GroupSlideOver({ groupId, onClose }: Props) {
  const group = useGroup(groupId);
  const account = useAccountSummary();
  const [deleting, setDeleting] = useState(false);
  const [tab, setTab] = useState("members");
  const [confirmingAdmin, setConfirmingAdmin] = useState(false);
  const setAdmin = useSetGroupAccountAdmin(groupId ?? "");
  const { toast } = useToast();
  const data = group.data;
  const admin = holdsAccountAdmin(data);
  const ruleSet = account.data && data ? ruleSetName.group(account.data.id, data.id) : null;
  return (
    <SlideOver
      open={groupId !== null}
      onOpenChange={(open) => {
        if (!open) {
          setTab("members");
          onClose();
        }
      }}
      title={data?.displayName ?? "Group"}
      subtitle={
        data ? (
          <span className="flex flex-wrap items-center gap-1.5">
            {formatCount(data.members.length)} member{data.members.length === 1 ? "" : "s"}
            <AccountAdminChip identity={data} />
          </span>
        ) : undefined
      }
      actions={
        data ? (
          <>
            <Button size="sm" variant="ghost" onClick={() => setConfirmingAdmin(true)}>
              {accountAdminActionLabel(admin)}
            </Button>
            <Button size="sm" variant="ghost" icon={Trash2} onClick={() => setDeleting(true)}>
              Delete
            </Button>
          </>
        ) : null
      }
      expandable
    >
      {group.isError ? (
        <ErrorBanner error={group.error} onRetry={() => void group.refetch()} />
      ) : !data ? (
        <Skeleton className="h-40 w-full" />
      ) : (
        <Tabs
          aria-label="Group sections"
          value={tab}
          onValueChange={setTab}
          items={[
            { value: "members", label: "Members" },
            { value: "roles", label: "Roles" },
          ]}
        >
          <TabPanel value="members">
            <div className="flex flex-col gap-3">
              <Card title="Add a member">
                <AddGroupMemberForm groupId={data.id} groupName={data.displayName} />
              </Card>
              <Card title="Members" flush>
                <GroupMembersTable groupId={data.id} groupName={data.displayName} members={data.members} />
              </Card>
            </div>
          </TabPanel>
          <TabPanel value="roles">
            <RuleSetRoles name={ruleSet} roles={contract.identityRoles.group} subject={`group ${data.displayName}`} />
          </TabPanel>
        </Tabs>
      )}
      <AccountAdminDialog
        target={confirmingAdmin && data ? { kind: "group", name: data.displayName, admin } : null}
        onClose={() => {
          setConfirmingAdmin(false);
          setAdmin.reset();
        }}
        pending={setAdmin.isPending}
        error={setAdmin.error}
        onConfirm={() =>
          setAdmin.mutate(!admin, {
            onSuccess: (updated) => {
              toast({ title: admin ? `${updated.displayName} no longer makes its members account admins.` : `Members of ${updated.displayName} are now account admins.` });
              setConfirmingAdmin(false);
            },
          })
        }
      />
      <DeleteGroupDialog group={data ?? null} open={deleting} onOpenChange={setDeleting} onDeleted={onClose} />
    </SlideOver>
  );
}

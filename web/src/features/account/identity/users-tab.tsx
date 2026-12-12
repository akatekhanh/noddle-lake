"use client";

import { useState } from "react";
import { Button, Card, ConfirmDialog, DataTable, EmptyState, StatusPill, Toolbar, useToast, type Column } from "@/components/kit";
import { includesText } from "@/lib/format";
import type { ScimUser } from "@/lib/api/types";
import { useUrlState } from "@/lib/url-state";
import { AccountAdminChip, AccountAdminDialog, accountAdminActionLabel, holdsAccountAdmin } from "./account-admin";
import { useSetUserAccountAdmin, useSetUserActive, useUsers } from "./identity-queries";

/** Account users (SCIM): list, deactivate and reactivate, give or remove account admin. Creating is in the page header. */
export function UsersTab() {
  const users = useUsers();
  const { get, patch } = useUrlState();
  const [toggling, setToggling] = useState<ScimUser | null>(null);
  const [roleChange, setRoleChange] = useState<ScimUser | null>(null);
  const setActive = useSetUserActive();
  const setAdmin = useSetUserAccountAdmin();
  const { toast } = useToast();
  const filter = get("q") ?? "";
  const rows = users.data?.filter((u) => includesText(`${u.userName ?? ""} ${u.displayName ?? ""}`, filter));

  const columns: Column<ScimUser>[] = [
    {
      id: "name",
      header: "User",
      flex: true,
      cell: (row) => (
        <span className="flex flex-col items-start">
          <span className="font-medium break-all text-ink">{row.userName}</span>
          {row.displayName && row.displayName !== row.userName ? <span className="text-xs text-muted">{row.displayName}</span> : null}
          {holdsAccountAdmin(row) ? (
            <span className="mt-1">
              <AccountAdminChip identity={row} />
            </span>
          ) : null}
        </span>
      ),
      sortValue: (row) => (row.userName ?? "").toLowerCase(),
    },
    { id: "status", header: "Status", cell: (row) => <StatusPill status={row.active === false ? "suspended" : "active"} label={row.active === false ? "Deactivated" : "Active"} /> },
    { id: "groups", header: "Groups", numeric: true, cell: (row) => row.groups?.length ?? 0, sortValue: (row) => row.groups?.length ?? 0, hideBelow: "sm" },
    {
      id: "actions",
      header: "",
      cell: (row) => {
        const roleLabel = accountAdminActionLabel(holdsAccountAdmin(row));
        return (
          <span className="flex flex-wrap justify-end gap-1">
            <Button size="sm" variant="ghost" onClick={() => setRoleChange(row)} aria-label={`${roleLabel}: ${row.userName}`}>
              {roleLabel}
            </Button>
            <Button size="sm" variant="ghost" onClick={() => setToggling(row)} aria-label={`${row.active === false ? "Reactivate" : "Deactivate"} ${row.userName}`}>
              {row.active === false ? "Reactivate" : "Deactivate"}
            </Button>
          </span>
        );
      },
    },
  ];

  const deactivating = toggling?.active !== false;
  const makingAdmin = !holdsAccountAdmin(roleChange);
  return (
    <>
      <Toolbar search={{ value: filter, onChange: (value) => patch({ q: value, page: null }), placeholder: "Filter users" }} />
      <Card flush>
        <DataTable
          aria-label="Users"
          urlPrefix="u_"
          columns={columns}
          rows={rows}
          rowKey={(row) => row.id ?? row.userName ?? ""}
          error={users.error}
          onRetry={() => void users.refetch()}
          defaultSort={{ id: "name", desc: false }}
          empty={
            filter ? (
              <EmptyState kind="no-matches" description={`No user matches "${filter}".`} />
            ) : (
              <EmptyState kind="no-data" title="No users" description="Users come from your identity provider through SCIM, or an account admin adds them here." />
            )
          }
        />
      </Card>
      <ConfirmDialog
        open={toggling !== null}
        onOpenChange={(open) => {
          if (!open) {
            setToggling(null);
            setActive.reset();
          }
        }}
        title={deactivating ? "Deactivate user" : "Reactivate user"}
        tone={deactivating ? "destructive" : "default"}
        description={
          deactivating ? (
            <>
              <span className="font-medium text-ink">{toggling?.userName}</span> is refused at once on every call, with any token. Their grants and ownerships
              stay until you reassign them.
            </>
          ) : (
            <>
              <span className="font-medium text-ink">{toggling?.userName}</span> can sign in again with the grants they had.
            </>
          )
        }
        confirmLabel={deactivating ? "Deactivate" : "Reactivate"}
        pending={setActive.isPending}
        error={setActive.error}
        onConfirm={() =>
          toggling?.id &&
          setActive.mutate(
            { id: toggling.id, active: !deactivating },
            {
              onSuccess: (user) => {
                toast({ title: `${user.userName ?? toggling.userName} ${deactivating ? "deactivated" : "reactivated"}.` });
                setToggling(null);
              },
            },
          )
        }
      />
      <AccountAdminDialog
        target={roleChange ? { kind: "user", name: roleChange.userName ?? "", admin: !makingAdmin } : null}
        onClose={() => {
          setRoleChange(null);
          setAdmin.reset();
        }}
        pending={setAdmin.isPending}
        error={setAdmin.error}
        onConfirm={() =>
          roleChange?.id &&
          setAdmin.mutate(
            { id: roleChange.id, admin: makingAdmin },
            {
              onSuccess: (user) => {
                toast({ title: `${user.userName ?? roleChange.userName} ${makingAdmin ? "is now an account admin" : "is no longer an account admin"}.` });
                setRoleChange(null);
              },
            },
          )
        }
      />
    </>
  );
}

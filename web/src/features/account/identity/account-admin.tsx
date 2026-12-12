"use client";

import { Chip, ConfirmDialog } from "@/components/kit";
import { ACCOUNT_ADMIN } from "@/lib/api/endpoints/identity";
import type { AccountRole } from "@/lib/api/types";

// The account_admin role on a user, service principal or group
// (business-spec actors.account_admin, AC-ID-03): the chip shown under the
// name when the identity holds it directly, and the confirmation that gives
// or removes it. Each tab puts the action next to its active toggle.

type WithRoles = { roles?: { value?: AccountRole }[] } | null | undefined;

/** Whether the identity holds the account_admin role directly. */
export function holdsAccountAdmin(identity: WithRoles): boolean {
  return identity?.roles?.some((role) => role.value === ACCOUNT_ADMIN) ?? false;
}

/** Small flag under an identity's name, only when it holds the role. */
export function AccountAdminChip({ identity }: { identity: WithRoles }) {
  return holdsAccountAdmin(identity) ? <Chip tone="accent">Account admin</Chip> : null;
}

/** Label of the action that flips the role. */
export function accountAdminActionLabel(admin: boolean): string {
  return admin ? "Remove account admin" : "Make account admin";
}

export type AccountAdminTarget = {
  kind: "user" | "service principal" | "group";
  name: string;
  admin: boolean;
};

type Props = {
  /** The identity whose role changes; `admin` is whether it holds the role now. Null closes the dialog. */
  target: AccountAdminTarget | null;
  onClose: () => void;
  onConfirm: () => void;
  pending: boolean;
  error: unknown;
};

/** Confirms giving or removing account_admin; the server's refusal (e.g. the last admin) shows inline. */
export function AccountAdminDialog({ target, onClose, onConfirm, pending, error }: Props) {
  const removing = target?.admin === true;
  const name = <span className="font-medium text-ink">{target?.name}</span>;
  const who = target?.kind === "group" ? <>Every member of {name}</> : name;
  return (
    <ConfirmDialog
      open={target !== null}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      title={accountAdminActionLabel(removing)}
      tone={removing ? "destructive" : "default"}
      description={
        removing ? (
          <>
            {who} stops being an account admin at once, unless the role also comes from {target?.kind === "group" ? "another group" : "a group"}. Grants,
            ownerships and workspace roles stay.
          </>
        ) : (
          <>{who} becomes an account admin at once and can manage the account, its identities, metastores and workspaces.</>
        )
      }
      confirmLabel={removing ? "Remove" : "Make account admin"}
      pending={pending}
      error={error}
      onConfirm={onConfirm}
    />
  );
}

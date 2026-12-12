"use client";

import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Input, useToast } from "@/components/kit";
import { useGroups } from "@/lib/api/queries";
import type { MetastoreInfo } from "@/lib/api/types";
import { isValidName } from "@/lib/session/dev-token";
import { NAME_RULE } from "@/lib/session/rules";
import { useUpdateMetastore } from "../queries";

type Props = { metastore: MetastoreInfo; open: boolean; onOpenChange: (open: boolean) => void };

/** Changes the metastore admin to a user or a group (updateMetastore owner). */
export function ChangeAdminDialog({ metastore, open, onOpenChange }: Props) {
  const [owner, setOwner] = useState("");
  const [touched, setTouched] = useState(false);
  const update = useUpdateMetastore(metastore.metastore_id);
  const groups = useGroups();
  const { toast } = useToast();
  const name = owner.trim();
  const error = touched && !isValidName(name) ? NAME_RULE : touched && name === metastore.owner ? `${name} is already the metastore admin.` : null;

  const close = (next: boolean) => {
    if (!next) {
      setOwner("");
      setTouched(false);
      update.reset();
    }
    onOpenChange(next);
  };

  const submit = () => {
    setTouched(true);
    if (!isValidName(name) || name === metastore.owner) return;
    update.mutate(
      { owner: name },
      {
        onSuccess: (changed) => {
          toast({ title: `${changed.owner} is now the metastore admin.` });
          close(false);
        },
      },
    );
  };

  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title="Change metastore admin"
      description={`Now ${metastore.owner}. The new admin manages grants and ownership of every securable in ${metastore.name}; the current one loses that role.`}
      dismissible={owner === ""}
      footer={
        <>
          <Button onClick={() => close(false)}>Cancel</Button>
          <Button variant="primary" loading={update.isPending} onClick={submit}>
            Change admin
          </Button>
        </>
      }
    >
      <form
        className="flex flex-col gap-4"
        onSubmit={(event) => {
          event.preventDefault();
          submit();
        }}
      >
        <Field id="metastore-admin" label="User or group" hint="A group lets several people share the role." error={error}>
          <Input id="metastore-admin" list="metastore-admin-groups" value={owner} onChange={(event) => setOwner(event.target.value)} aria-invalid={error ? true : undefined} />
        </Field>
        <datalist id="metastore-admin-groups">
          {(groups.data ?? []).map((group) => (
            <option key={group.id} value={group.displayName} />
          ))}
        </datalist>
        {update.error ? <ErrorBanner error={update.error} /> : null}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}

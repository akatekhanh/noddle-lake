"use client";

import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Input, Select, useToast } from "@/components/kit";
import { message } from "@/lib/api/errors";
import { useGroups } from "@/lib/api/queries";
import type { PermissionLevelInfo } from "@/lib/api/types";
import { OWNER_LEVEL } from "./acl-model";
import { useWriteObjectPermissions, type ObjectTarget } from "./queries";

type Props = {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  target: ObjectTarget;
  objectLabel: string;
  levels: PermissionLevelInfo[];
};

/** Adds one level for a principal with PATCH, which never lowers or removes an entry. */
export function ObjectGrantDialog({ open, onOpenChange, target, objectLabel, levels }: Props) {
  const grantable = levels.map((l) => l.permission_level ?? "").filter((l) => l !== "" && l !== OWNER_LEVEL);
  const [principal, setPrincipal] = useState("");
  const [level, setLevel] = useState("");
  const [touched, setTouched] = useState(false);
  const groups = useGroups();
  const write = useWriteObjectPermissions(target);
  const { toast } = useToast();
  const chosen = level || grantable[0] || "";
  const principalError = touched && principal.trim() === "" ? "Enter a user, service principal or group." : null;
  const hint = levels.find((l) => l.permission_level === chosen)?.description;

  const close = (next: boolean) => {
    if (!next) {
      setPrincipal("");
      setLevel("");
      setTouched(false);
      write.reset();
    }
    onOpenChange(next);
  };

  const submit = () => {
    setTouched(true);
    if (principal.trim() === "" || chosen === "") return;
    write.mutate(
      { mode: "add", body: { access_control_list: [{ principal: principal.trim(), permission_level: chosen }] } },
      {
        onSuccess: () => {
          toast({ title: message("privileges_updated") });
          close(false);
        },
      },
    );
  };

  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title="Grant access"
      description={`On ${objectLabel}. Adds a level; existing entries stay.`}
      dismissible={principal === ""}
      footer={
        <>
          <Button onClick={() => close(false)}>Cancel</Button>
          <Button variant="primary" loading={write.isPending} onClick={submit}>
            Grant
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
        <Field id="object-acl-principal" label="Principal" hint="A user or service principal name, or an account group." error={principalError}>
          <Input
            id="object-acl-principal"
            list="object-acl-groups"
            autoComplete="off"
            value={principal}
            onChange={(event) => setPrincipal(event.target.value)}
            aria-invalid={principalError ? true : undefined}
          />
          <datalist id="object-acl-groups">
            {groups.data?.map((group) => <option key={group.id} value={group.displayName} />)}
          </datalist>
        </Field>
        <Field id="object-acl-level" label="Level" hint={hint}>
          <Select id="object-acl-level" aria-label="Level" value={chosen} onValueChange={setLevel} options={grantable.map((l) => ({ value: l, label: l }))} />
        </Field>
        {write.error ? <ErrorBanner error={write.error} /> : null}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}

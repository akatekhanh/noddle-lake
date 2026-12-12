"use client";

import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Input, useToast } from "@/components/kit";
import { message } from "@/lib/api/errors";
import { useGroups } from "@/lib/api/queries";
import type { SecurableType } from "@/lib/api/types";
import { PrivilegeChecklist } from "./privilege-checklist";
import { useUpdatePermissions } from "./queries";

type Props = {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  type: SecurableType;
  fullName: string;
  /** Restricts the offered privileges (the system catalog); absent: every privilege of the type. */
  grantable?: readonly string[];
};

/** Grant one or more privileges to a user, service principal or account group. */
export function GrantDialog({ open, onOpenChange, type, fullName, grantable }: Props) {
  const [principal, setPrincipal] = useState("");
  const [selected, setSelected] = useState<string[]>([]);
  const [touched, setTouched] = useState(false);
  const groups = useGroups();
  const update = useUpdatePermissions(type, fullName);
  const { toast } = useToast();

  const principalError = touched && principal.trim() === "" ? "Enter a user, service principal or group." : null;
  const privilegeError = touched && selected.length === 0 ? "Pick at least one privilege." : null;
  const dirty = principal !== "" || selected.length > 0;

  const close = (next: boolean) => {
    if (!next) {
      setPrincipal("");
      setSelected([]);
      setTouched(false);
      update.reset();
    }
    onOpenChange(next);
  };

  const submit = () => {
    setTouched(true);
    if (principal.trim() === "" || selected.length === 0) return;
    update.mutate([{ principal: principal.trim(), add: selected }], {
      onSuccess: () => {
        toast({ title: message("privileges_updated") });
        close(false);
      },
    });
  };

  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title="Grant privileges"
      description={`On ${type} ${fullName}`}
      dismissible={!dirty}
      footer={
        <>
          <Button onClick={() => close(false)}>Cancel</Button>
          <Button variant="primary" loading={update.isPending} onClick={submit}>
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
        <Field id="grant-principal" label="Principal" hint="A user or service principal name, or an account group." error={principalError}>
          <Input
            id="grant-principal"
            list="grant-principal-groups"
            autoComplete="off"
            value={principal}
            onChange={(event) => setPrincipal(event.target.value)}
            aria-invalid={principalError ? true : undefined}
          />
          <datalist id="grant-principal-groups">
            {groups.data?.map((group) => <option key={group.id} value={group.displayName} />)}
          </datalist>
        </Field>
        <PrivilegeChecklist type={type} selected={selected} onChange={setSelected} error={privilegeError} only={grantable} />
        {update.error ? <ErrorBanner error={update.error} /> : null}
      </form>
    </Dialog>
  );
}

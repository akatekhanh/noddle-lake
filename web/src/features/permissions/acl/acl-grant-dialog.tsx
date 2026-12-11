"use client";

import { useMutation } from "@tanstack/react-query";
import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Input, Select, useToast } from "@/components/kit";
import { message } from "@/lib/api/errors";
import { useGroups } from "@/lib/api/queries";
import { describeLevel, grantableLevels, type WorkspaceObjectType } from "./acl-levels";
import type { AclWriter } from "./acl-panel";

type Props = {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  type: WorkspaceObjectType;
  objectLabel: string;
  writer: AclWriter;
};

/** Grants one ACL level to a user, service principal or group. */
export function AclGrantDialog({ open, onOpenChange, type, objectLabel, writer }: Props) {
  const levels = grantableLevels(type);
  const [principal, setPrincipal] = useState("");
  const [level, setLevel] = useState(levels[0] ?? "");
  const [touched, setTouched] = useState(false);
  const groups = useGroups();
  const update = useMutation({ mutationFn: writer.update, onSuccess: writer.onUpdated });
  const { toast } = useToast();
  const principalError = touched && principal.trim() === "" ? "Enter a user, service principal or group." : null;

  const close = (next: boolean) => {
    if (!next) {
      setPrincipal("");
      setLevel(levels[0] ?? "");
      setTouched(false);
      update.reset();
    }
    onOpenChange(next);
  };

  const submit = () => {
    setTouched(true);
    if (principal.trim() === "" || level === "") return;
    update.mutate([{ principal: principal.trim(), add: [level] }], {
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
      title="Grant access"
      description={`On ${objectLabel}`}
      dismissible={principal === ""}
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
        <Field id="acl-principal" label="Principal" hint="A user or service principal name, or an account group." error={principalError}>
          <Input
            id="acl-principal"
            list="acl-principal-groups"
            autoComplete="off"
            value={principal}
            onChange={(event) => setPrincipal(event.target.value)}
            aria-invalid={principalError ? true : undefined}
          />
          <datalist id="acl-principal-groups">
            {groups.data?.map((group) => <option key={group.id} value={group.displayName} />)}
          </datalist>
        </Field>
        <Field id="acl-level" label="Level" hint={level ? describeLevel(type, level) : undefined}>
          <Select id="acl-level" aria-label="Level" value={level} onValueChange={setLevel} options={levels.map((l) => ({ value: l, label: l }))} />
        </Field>
        {update.error ? <ErrorBanner error={update.error} /> : null}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}

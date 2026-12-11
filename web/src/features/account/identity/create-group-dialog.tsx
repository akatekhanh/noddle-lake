"use client";

import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Input, useToast } from "@/components/kit";
import type { ScimGroup } from "@/lib/api/types";
import { useCreateGroup } from "../queries";

type Props = { open: boolean; onOpenChange: (open: boolean) => void; onCreated: (group: ScimGroup) => void };

/** Creates an account group (SCIM); members are added in its slide-over. */
export function CreateGroupDialog({ open, onOpenChange, onCreated }: Props) {
  const [name, setName] = useState("");
  const [touched, setTouched] = useState(false);
  const create = useCreateGroup();
  const { toast } = useToast();
  const nameError = touched && name.trim() === "" ? "Enter a group name." : null;

  const close = (next: boolean) => {
    if (!next) {
      setName("");
      setTouched(false);
      create.reset();
    }
    onOpenChange(next);
  };

  const submit = () => {
    setTouched(true);
    if (name.trim() === "") return;
    create.mutate(name.trim(), {
      onSuccess: (group) => {
        toast({ title: `Group ${group.displayName} created.` });
        close(false);
        onCreated(group);
      },
    });
  };

  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title="Create group"
      description="Grants and workspace memberships given to a group apply to its members."
      dismissible={name === ""}
      footer={
        <>
          <Button onClick={() => close(false)}>Cancel</Button>
          <Button variant="primary" loading={create.isPending} onClick={submit}>
            Create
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
        <Field id="group-name" label="Name" hint="Unique in the account; grants name the group by it." error={nameError}>
          <Input id="group-name" value={name} onChange={(event) => setName(event.target.value)} aria-invalid={nameError ? true : undefined} />
        </Field>
        {create.error ? <ErrorBanner error={create.error} /> : null}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}

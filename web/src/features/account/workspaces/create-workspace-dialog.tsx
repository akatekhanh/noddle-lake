"use client";

import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Input, useToast } from "@/components/kit";
import { useCreateWorkspace } from "@/lib/api/queries";
import { isValidName } from "@/lib/session/dev-token";

type Props = { open: boolean; onOpenChange: (open: boolean) => void };

/** Needs ACCOUNT_ADMIN. The name is also what development tokens use after `@`. */
export function CreateWorkspaceDialog({ open, onOpenChange }: Props) {
  const [name, setName] = useState("");
  const [touched, setTouched] = useState(false);
  const create = useCreateWorkspace();
  const { toast } = useToast();
  const nameError = touched && !isValidName(name.trim()) ? "Use letters, digits, dot, dash or underscore (up to 64)." : null;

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
    if (!isValidName(name.trim())) return;
    create.mutate(name.trim(), {
      onSuccess: (workspace) => {
        toast({ title: `Workspace ${workspace.name} created.` });
        close(false);
      },
    });
  };

  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title="Create workspace"
      description="You become its workspace admin."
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
        <Field id="workspace-name" label="Name" hint="Unique in the account." error={nameError}>
          <Input id="workspace-name" value={name} onChange={(event) => setName(event.target.value)} aria-invalid={nameError ? true : undefined} />
        </Field>
        {create.error ? <ErrorBanner error={create.error} /> : null}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}

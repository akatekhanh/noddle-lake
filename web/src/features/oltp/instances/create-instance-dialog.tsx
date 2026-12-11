"use client";

import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Input, useToast } from "@/components/kit";
import type { DatabaseInstance } from "@/lib/api/types";
import { useCreateInstance } from "../queries";

// openapi CreateDatabaseInstance.name pattern.
const NAME = /^[a-z_][a-z0-9_]{0,62}$/;

type Props = { open: boolean; onOpenChange: (open: boolean) => void; onCreated: (instance: DatabaseInstance) => void };

/** Any workspace member may create an instance and becomes its IS_OWNER. */
export function CreateInstanceDialog({ open, onOpenChange, onCreated }: Props) {
  const [name, setName] = useState("");
  const [touched, setTouched] = useState(false);
  const create = useCreateInstance();
  const { toast } = useToast();
  const nameError = touched && !NAME.test(name) ? "Lowercase letters, digits and underscores; start with a letter or underscore (up to 63)." : null;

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
    if (!NAME.test(name)) return;
    create.mutate(name, {
      onSuccess: (instance) => {
        toast({ title: `Instance ${instance.name} is provisioning.` });
        close(false);
        onCreated(instance);
      },
    });
  };

  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title="Create database instance"
      description="A Postgres database in this workspace's data plane. You become its owner; provisioning runs as a job."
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
        <Field id="instance-name" label="Name" hint="Unique in the workspace." error={nameError}>
          <Input
            id="instance-name"
            value={name}
            onChange={(event) => setName(event.target.value)}
            aria-invalid={nameError ? true : undefined}
            autoComplete="off"
          />
        </Field>
        {create.error ? <ErrorBanner error={create.error} /> : null}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}

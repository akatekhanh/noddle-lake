"use client";

import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Input, useToast } from "@/components/kit";
import type { ScimServicePrincipal } from "@/lib/api/types";
import { useCreateServicePrincipal } from "./identity-queries";

type Props = { open: boolean; onOpenChange: (open: boolean) => void; onCreated: (sp: ScimServicePrincipal) => void };

/** Creates a service principal; you become its SERVICE_PRINCIPAL_MANAGER and add secrets in its panel. */
export function CreateServicePrincipalDialog({ open, onOpenChange, onCreated }: Props) {
  const [name, setName] = useState("");
  const [touched, setTouched] = useState(false);
  const create = useCreateServicePrincipal();
  const { toast } = useToast();
  const error = touched && name.trim() === "" ? "Enter a display name." : null;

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
      onSuccess: (sp) => {
        toast({ title: `Service principal ${sp.displayName ?? name.trim()} created.` });
        close(false);
        onCreated(sp);
      },
    });
  };

  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title="Create service principal"
      description="An identity for jobs, apps and automation. It signs in with OAuth client secrets only."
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
        <Field id="sp-name" label="Display name" error={error}>
          <Input id="sp-name" value={name} onChange={(event) => setName(event.target.value)} aria-invalid={error ? true : undefined} />
        </Field>
        {create.error ? <ErrorBanner error={create.error} /> : null}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}

"use client";

import { useState } from "react";
import { Field, Input, Textarea, useToast } from "@/components/kit";
import { FormDialog, NAME_ERROR, SECURABLE_NAME } from "./form-dialog";
import { useCreateServiceCredential } from "./queries";

type Props = { open: boolean; onOpenChange: (open: boolean) => void; onCreated: (name: string) => void };

/** Needs CREATE SERVICE CREDENTIAL on the metastore; callers need ACCESS on it. */
export function CreateServiceCredentialDialog({ open, onOpenChange, onCreated }: Props) {
  const [name, setName] = useState("");
  const [role, setRole] = useState("");
  const [comment, setComment] = useState("");
  const [touched, setTouched] = useState(false);
  const create = useCreateServiceCredential();
  const { toast } = useToast();
  const errors = {
    name: touched && !SECURABLE_NAME.test(name.trim()) ? NAME_ERROR : null,
    role: touched && role.trim() === "" ? "Enter the role jobs assume." : null,
  };

  const close = (next: boolean) => {
    if (!next) {
      setName("");
      setRole("");
      setComment("");
      setTouched(false);
      create.reset();
    }
    onOpenChange(next);
  };

  const submit = () => {
    setTouched(true);
    if (!SECURABLE_NAME.test(name.trim()) || role.trim() === "") return;
    create.mutate(
      { name: name.trim(), role_arn: role.trim(), comment: comment.trim() || undefined },
      {
        onSuccess: (credential) => {
          toast({ title: `Service credential ${credential.name} created.` });
          close(false);
          onCreated(credential.name ?? name.trim());
        },
      },
    );
  };

  return (
    <FormDialog
      open={open}
      onOpenChange={close}
      title="Create service credential"
      description="Lets jobs call a cloud service as a role. You become its owner."
      pending={create.isPending}
      error={create.error}
      dirty={name !== "" || role !== "" || comment !== ""}
      onSubmit={submit}
    >
      <Field id="svc-name" label="Name" error={errors.name}>
        <Input id="svc-name" value={name} onChange={(event) => setName(event.target.value)} aria-invalid={errors.name ? true : undefined} />
      </Field>
      <Field id="svc-role" label="Role" error={errors.role}>
        <Input id="svc-role" className="font-mono" value={role} onChange={(event) => setRole(event.target.value)} />
      </Field>
      <Field id="svc-comment" label="Comment" hint="Optional.">
        <Textarea id="svc-comment" rows={2} value={comment} onChange={(event) => setComment(event.target.value)} />
      </Field>
    </FormDialog>
  );
}

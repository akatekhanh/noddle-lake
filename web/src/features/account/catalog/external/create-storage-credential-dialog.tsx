"use client";

import { useState } from "react";
import { Field, Input, Select, Textarea, useToast } from "@/components/kit";
import type { StorageCredentialKind } from "@/lib/api/types";
import { CheckboxField, FormDialog, NAME_ERROR, SECURABLE_NAME } from "./form-dialog";
import { useCreateStorageCredential } from "./queries";

type Props = { open: boolean; onOpenChange: (open: boolean) => void; onCreated: (name: string) => void };

const KINDS = [
  { value: "s3_role", label: "IAM role (assumed through STS)" },
  { value: "s3_access_key", label: "Access key (development storage)" },
];

/** Needs CREATE STORAGE CREDENTIAL on the metastore. Keys are write-only. */
export function CreateStorageCredentialDialog({ open, onOpenChange, onCreated }: Props) {
  const empty = { name: "", kind: "s3_role" as StorageCredentialKind, role: "", keyId: "", secret: "", readOnly: false, comment: "" };
  const [form, setForm] = useState(empty);
  const [touched, setTouched] = useState(false);
  const create = useCreateStorageCredential();
  const { toast } = useToast();
  const set = (patch: Partial<typeof empty>) => setForm((current) => ({ ...current, ...patch }));
  const errors = {
    name: touched && !SECURABLE_NAME.test(form.name.trim()) ? NAME_ERROR : null,
    role: touched && form.kind === "s3_role" && form.role.trim() === "" ? "Enter the role to assume." : null,
    key: touched && form.kind === "s3_access_key" && (form.keyId.trim() === "" || form.secret === "") ? "Enter the access key id and secret." : null,
  };

  const close = (next: boolean) => {
    if (!next) {
      setForm(empty);
      setTouched(false);
      create.reset();
    }
    onOpenChange(next);
  };

  const submit = () => {
    setTouched(true);
    const invalid =
      !SECURABLE_NAME.test(form.name.trim()) ||
      (form.kind === "s3_role" ? form.role.trim() === "" : form.keyId.trim() === "" || form.secret === "");
    if (invalid) return;
    create.mutate(
      {
        name: form.name.trim(),
        kind: form.kind,
        ...(form.kind === "s3_role" ? { role_arn: form.role.trim() } : { access_key_id: form.keyId.trim(), secret_access_key: form.secret }),
        read_only: form.readOnly,
        comment: form.comment.trim() || undefined,
      },
      {
        onSuccess: (credential) => {
          toast({ title: `Storage credential ${credential.name} created.` });
          close(false);
          onCreated(credential.name ?? form.name.trim());
        },
      },
    );
  };

  return (
    <FormDialog
      open={open}
      onOpenChange={close}
      title="Create storage credential"
      description="You become its owner. Keys are sent once and never shown again."
      pending={create.isPending}
      error={create.error}
      dirty={form.name !== "" || form.role !== "" || form.keyId !== "" || form.secret !== ""}
      onSubmit={submit}
    >
      <Field id="sc-name" label="Name" error={errors.name}>
        <Input id="sc-name" value={form.name} onChange={(event) => set({ name: event.target.value })} aria-invalid={errors.name ? true : undefined} />
      </Field>
      <Field id="sc-kind" label="Kind">
        <Select id="sc-kind" aria-label="Kind" value={form.kind} onValueChange={(value) => set({ kind: value as StorageCredentialKind })} options={KINDS} />
      </Field>
      {form.kind === "s3_role" ? (
        <Field id="sc-role" label="Role" hint="The role the metastore assumes; its trust policy must allow the metastore." error={errors.role}>
          <Input id="sc-role" className="font-mono" value={form.role} onChange={(event) => set({ role: event.target.value })} />
        </Field>
      ) : (
        <>
          <Field id="sc-key-id" label="Access key id" error={errors.key}>
            <Input id="sc-key-id" className="font-mono" autoComplete="off" value={form.keyId} onChange={(event) => set({ keyId: event.target.value })} />
          </Field>
          <Field id="sc-secret" label="Secret access key" hint="Write-only: stored, never returned or audited.">
            <Input id="sc-secret" type="password" autoComplete="new-password" value={form.secret} onChange={(event) => set({ secret: event.target.value })} />
          </Field>
        </>
      )}
      <CheckboxField id="sc-read-only" label="Read only" hint="Locations using it can only be read." checked={form.readOnly} onChange={(readOnly) => set({ readOnly })} />
      <Field id="sc-comment" label="Comment" hint="Optional.">
        <Textarea id="sc-comment" rows={2} value={form.comment} onChange={(event) => set({ comment: event.target.value })} />
      </Field>
    </FormDialog>
  );
}

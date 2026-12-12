"use client";

import { useState } from "react";
import { Field, Input, Select, Textarea, useToast } from "@/components/kit";
import { CheckboxField, FormDialog, NAME_ERROR, SECURABLE_NAME } from "./form-dialog";
import { useCreateExternalLocation, useStorageCredentials } from "./queries";

type Props = { open: boolean; onOpenChange: (open: boolean) => void; onCreated: (name: string) => void };

/** Needs CREATE EXTERNAL LOCATION on the metastore and on the storage credential. */
export function CreateExternalLocationDialog({ open, onOpenChange, onCreated }: Props) {
  const [name, setName] = useState("");
  const [url, setUrl] = useState("");
  const [credential, setCredential] = useState("");
  const [readOnly, setReadOnly] = useState(false);
  const [comment, setComment] = useState("");
  const [touched, setTouched] = useState(false);
  const credentials = useStorageCredentials();
  const create = useCreateExternalLocation();
  const { toast } = useToast();
  const errors = {
    name: touched && !SECURABLE_NAME.test(name.trim()) ? NAME_ERROR : null,
    url: touched && !/^s3:\/\/[^/]+/.test(url.trim()) ? "Enter an s3://bucket/prefix URL." : null,
    credential: touched && credential === "" ? "Pick the storage credential that reaches this path." : null,
  };

  const close = (next: boolean) => {
    if (!next) {
      setName("");
      setUrl("");
      setCredential("");
      setReadOnly(false);
      setComment("");
      setTouched(false);
      create.reset();
    }
    onOpenChange(next);
  };

  const submit = () => {
    setTouched(true);
    if (!SECURABLE_NAME.test(name.trim()) || !/^s3:\/\/[^/]+/.test(url.trim()) || credential === "") return;
    create.mutate(
      { name: name.trim(), url: url.trim(), credential_name: credential, read_only: readOnly, comment: comment.trim() || undefined },
      {
        onSuccess: (location) => {
          toast({ title: `External location ${location.name} created.` });
          close(false);
          onCreated(location.name ?? name.trim());
        },
      },
    );
  };

  return (
    <FormDialog
      open={open}
      onOpenChange={close}
      title="Create external location"
      description="A storage path reached through a storage credential. It may not overlap another location or a managed storage root."
      pending={create.isPending}
      error={create.error}
      dirty={name !== "" || url !== "" || comment !== ""}
      onSubmit={submit}
    >
      <Field id="el-name" label="Name" error={errors.name}>
        <Input id="el-name" value={name} onChange={(event) => setName(event.target.value)} aria-invalid={errors.name ? true : undefined} />
      </Field>
      <Field id="el-url" label="URL" error={errors.url}>
        <Input id="el-url" className="font-mono" placeholder="s3://bucket/prefix" value={url} onChange={(event) => setUrl(event.target.value)} />
      </Field>
      <Field id="el-credential" label="Storage credential" error={errors.credential}>
        <Select
          id="el-credential"
          aria-label="Storage credential"
          value={credential}
          onValueChange={setCredential}
          placeholder={credentials.data?.length === 0 ? "Create a storage credential first" : "Pick a credential"}
          options={(credentials.data ?? []).map((c) => ({ value: c.name ?? "", label: c.name ?? "" }))}
        />
      </Field>
      <CheckboxField id="el-read-only" label="Read only" checked={readOnly} onChange={setReadOnly} />
      <Field id="el-comment" label="Comment" hint="Optional.">
        <Textarea id="el-comment" rows={2} value={comment} onChange={(event) => setComment(event.target.value)} />
      </Field>
    </FormDialog>
  );
}

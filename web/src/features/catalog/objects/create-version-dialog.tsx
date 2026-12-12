"use client";

import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Input, Textarea, useToast } from "@/components/kit";
import { useCreateModelVersion } from "./queries";

type Props = { model: string; storageLocation?: string; open: boolean; onOpenChange: (open: boolean) => void };

/** Registers a version from artifacts under the model's storage. Needs CREATE MODEL VERSION on the model. */
export function CreateVersionDialog({ model, storageLocation, open, onOpenChange }: Props) {
  const [source, setSource] = useState("");
  const [comment, setComment] = useState("");
  const [touched, setTouched] = useState(false);
  const create = useCreateModelVersion(model);
  const { toast } = useToast();
  const sourceError = touched && source.trim() === "" ? "Enter the storage path of the model artifacts." : null;

  const close = (next: boolean) => {
    if (!next) {
      setSource("");
      setComment("");
      setTouched(false);
      create.reset();
    }
    onOpenChange(next);
  };

  const submit = () => {
    setTouched(true);
    if (source.trim() === "") return;
    create.mutate(
      { source: source.trim(), comment: comment.trim() || undefined },
      {
        onSuccess: (version) => {
          toast({ title: `Version ${version.version} registered; it is ready once its files are finalized.` });
          close(false);
        },
      },
    );
  };

  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title="New version"
      description={`Of ${model}. The version stays pending until its files are finalized.`}
      dismissible={source === "" && comment === ""}
      footer={
        <>
          <Button onClick={() => close(false)}>Cancel</Button>
          <Button variant="primary" loading={create.isPending} onClick={submit}>
            Register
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
        <Field
          id="version-source"
          label="Source"
          hint={storageLocation ? `A path under ${storageLocation}.` : "A path under the model's storage location."}
          error={sourceError}
        >
          <Input id="version-source" className="font-mono" value={source} onChange={(event) => setSource(event.target.value)} />
        </Field>
        <Field id="version-comment" label="Comment" hint="Optional.">
          <Textarea id="version-comment" rows={2} value={comment} onChange={(event) => setComment(event.target.value)} />
        </Field>
        {create.error ? <ErrorBanner error={create.error} /> : null}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}

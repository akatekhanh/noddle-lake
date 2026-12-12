"use client";

import { useRouter } from "next/navigation";
import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Input, Textarea, useToast } from "@/components/kit";
import { useObjectHref } from "../use-catalog-href";
import { NAME_PATTERN } from "./format";
import { useCreateModel } from "./queries";

type Props = { catalog: string; schema: string; open: boolean; onOpenChange: (open: boolean) => void };

/** A registered model with no versions yet. Needs CREATE MODEL on the schema. */
export function CreateModelDialog({ catalog, schema, open, onOpenChange }: Props) {
  const [name, setName] = useState("");
  const [comment, setComment] = useState("");
  const [touched, setTouched] = useState(false);
  const create = useCreateModel(catalog, schema);
  const router = useRouter();
  const objectHref = useObjectHref();
  const { toast } = useToast();
  const nameError = touched && !NAME_PATTERN.test(name.trim()) ? "Enter a name: letters, digits and underscores." : null;

  const close = (next: boolean) => {
    if (!next) {
      setName("");
      setComment("");
      setTouched(false);
      create.reset();
    }
    onOpenChange(next);
  };

  const submit = () => {
    setTouched(true);
    if (!NAME_PATTERN.test(name.trim())) return;
    create.mutate(
      { name: name.trim(), comment: comment.trim() || undefined },
      {
        onSuccess: (model) => {
          toast({ title: `Model ${model.full_name ?? model.name} created.` });
          close(false);
          router.push(objectHref(catalog, schema, model.name ?? name.trim(), "model"));
        },
      },
    );
  };

  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title="Create model"
      description={`A registered model in ${catalog}.${schema}. You become its owner and can add versions.`}
      dismissible={name === "" && comment === ""}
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
        <Field id="model-name" label="Name" error={nameError}>
          <Input id="model-name" value={name} onChange={(event) => setName(event.target.value)} aria-invalid={nameError ? true : undefined} />
        </Field>
        <Field id="model-comment" label="Comment" hint="Optional.">
          <Textarea id="model-comment" rows={2} value={comment} onChange={(event) => setComment(event.target.value)} />
        </Field>
        {create.error ? <ErrorBanner error={create.error} /> : null}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}

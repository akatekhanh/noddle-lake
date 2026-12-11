"use client";

import { useRouter } from "next/navigation";
import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Input, Textarea, useToast } from "@/components/kit";
import { useCatalogHref } from "../use-catalog-href";
import { useCreateSchema } from "../queries";

type Props = { catalog: string; open: boolean; onOpenChange: (open: boolean) => void };

/** Needs CREATE SCHEMA on the catalog. */
export function CreateSchemaDialog({ catalog, open, onOpenChange }: Props) {
  const [name, setName] = useState("");
  const [comment, setComment] = useState("");
  const [touched, setTouched] = useState(false);
  const create = useCreateSchema(catalog);
  const router = useRouter();
  const catalogHref = useCatalogHref();
  const { toast } = useToast();
  const nameError = touched && name.trim() === "" ? "Enter a schema name." : null;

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
    if (name.trim() === "") return;
    create.mutate(
      { name: name.trim(), comment: comment.trim() || undefined },
      {
        onSuccess: (schema) => {
          toast({ title: `Schema ${schema.full_name} created.` });
          close(false);
          router.push(catalogHref(catalog, schema.name));
        },
      },
    );
  };

  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title="Create schema"
      description={`In catalog ${catalog}. You become its owner.`}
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
        <Field id="schema-name" label="Name" error={nameError}>
          <Input id="schema-name" value={name} onChange={(event) => setName(event.target.value)} aria-invalid={nameError ? true : undefined} />
        </Field>
        <Field id="schema-comment" label="Comment" hint="Optional.">
          <Textarea id="schema-comment" rows={3} value={comment} onChange={(event) => setComment(event.target.value)} />
        </Field>
        {create.error ? <ErrorBanner error={create.error} /> : null}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}

"use client";

import { useRouter } from "next/navigation";
import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Input, Textarea, useToast } from "@/components/kit";
import { useCatalogHref } from "../use-catalog-href";
import { useCreateCatalog } from "../queries";

type Props = { open: boolean; onOpenChange: (open: boolean) => void };

/** Needs CREATE CATALOG on the metastore; the server says so inline when it is missing. */
export function CreateCatalogDialog({ open, onOpenChange }: Props) {
  const [name, setName] = useState("");
  const [comment, setComment] = useState("");
  const [touched, setTouched] = useState(false);
  const create = useCreateCatalog();
  const router = useRouter();
  const catalogHref = useCatalogHref();
  const { toast } = useToast();
  const nameError = touched && name.trim() === "" ? "Enter a catalog name." : null;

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
        onSuccess: (catalog) => {
          toast({ title: `Catalog ${catalog.name} created.` });
          close(false);
          router.push(catalogHref(catalog.name));
        },
      },
    );
  };

  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title="Create catalog"
      description="You become its owner. Its tables are stored in managed storage."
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
        <Field id="catalog-name" label="Name" error={nameError}>
          <Input id="catalog-name" value={name} onChange={(event) => setName(event.target.value)} aria-invalid={nameError ? true : undefined} />
        </Field>
        <Field id="catalog-comment" label="Comment" hint="Optional.">
          <Textarea id="catalog-comment" rows={3} value={comment} onChange={(event) => setComment(event.target.value)} />
        </Field>
        {create.error ? <ErrorBanner error={create.error} /> : null}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}

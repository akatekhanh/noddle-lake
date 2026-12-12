"use client";

import { useRouter } from "next/navigation";
import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Input, useToast } from "@/components/kit";
import type { CatalogInfo } from "@/lib/api/types";
import { isForeignCatalog } from "../foreign/foreign-catalog";
import { useDeleteCatalog } from "../queries";
import { useCatalogHref } from "../use-catalog-href";

type Props = { catalog: CatalogInfo; open: boolean; onOpenChange: (open: boolean) => void };

/**
 * Drops a catalog (deleteCatalog, needs MANAGE) once its name is typed back.
 * A managed catalog that still holds objects needs force; a foreign catalog's
 * schemas are a cached mirror, so it drops without it.
 */
export function DeleteCatalogDialog({ catalog, open, onOpenChange }: Props) {
  const name = catalog.name;
  const foreign = isForeignCatalog(catalog);
  const [typed, setTyped] = useState("");
  const [force, setForce] = useState(false);
  const remove = useDeleteCatalog(name);
  const router = useRouter();
  const catalogHref = useCatalogHref();
  const { toast } = useToast();
  const confirmed = typed === name;

  const resetForm = () => {
    setTyped("");
    setForce(false);
  };

  const close = (next: boolean) => {
    if (remove.isPending) return;
    if (!next) {
      resetForm();
      remove.reset();
    }
    onOpenChange(next);
  };

  // mutateAsync, not mutate's callbacks: the page drops this catalog's cached
  // detail on success, and the navigation must happen even if that unmounts us.
  const submit = async () => {
    if (!confirmed || remove.isPending) return;
    try {
      await remove.mutateAsync(foreign ? false : force);
    } catch {
      return; // shown inline from remove.error
    }
    toast({ title: `Catalog ${name} deleted.` });
    resetForm();
    onOpenChange(false);
    router.push(catalogHref());
  };

  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title="Delete catalog"
      description={foreign ? "Removes the catalog and its cached schema list. The remote database is not touched." : "Removes the catalog from the metastore."}
      dismissible={!remove.isPending && typed === ""}
      footer={
        <>
          <Button onClick={() => close(false)} disabled={remove.isPending}>
            Cancel
          </Button>
          <Button variant="destructive" loading={remove.isPending} disabled={!confirmed} onClick={() => void submit()}>
            Delete catalog
          </Button>
        </>
      }
    >
      <form
        className="flex flex-col gap-4 text-[13px] text-foreground"
        onSubmit={(event) => {
          event.preventDefault();
          void submit();
        }}
      >
        <p>
          Deleting <span className="font-mono text-ink">{name}</span> cannot be undone.
          {foreign ? null : " Data files in storage are not deleted by this action."}
        </p>
        {foreign ? null : (
          <div className="flex flex-col gap-0.5">
            <label htmlFor="delete-catalog-force" className="flex items-center gap-1.5">
              <input
                id="delete-catalog-force"
                type="checkbox"
                className="accent-accent"
                checked={force}
                onChange={(event) => setForce(event.target.checked)}
              />
              Also drop its schemas, tables, volumes, functions and models
            </label>
            <p className="pl-5 text-xs text-muted">Without this, a catalog that still holds objects is refused.</p>
          </div>
        )}
        <Field id="delete-catalog-name" label={`Type ${name} to confirm`}>
          <Input id="delete-catalog-name" value={typed} autoComplete="off" spellCheck={false} onChange={(event) => setTyped(event.target.value)} />
        </Field>
        {remove.error ? <ErrorBanner error={remove.error} /> : null}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}

"use client";

import { useRouter } from "next/navigation";
import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Input, Select, Textarea, useToast } from "@/components/kit";
import { useCatalogHref } from "../use-catalog-href";
import { useCreateCatalog } from "../queries";
import { useForeignConnections } from "./foreign-catalog";

type Props = { open: boolean; onOpenChange: (open: boolean) => void };

/**
 * A foreign catalog over a POSTGRESQL or MYSQL connection (ADR-032). Needs CREATE CATALOG on the
 * metastore and CREATE FOREIGN CATALOG on the connection; the server says so inline when either is missing.
 */
export function CreateForeignCatalogDialog({ open, onOpenChange }: Props) {
  const [name, setName] = useState("");
  const [connection, setConnection] = useState("");
  const [database, setDatabase] = useState("");
  const [comment, setComment] = useState("");
  const [touched, setTouched] = useState(false);
  const connections = useForeignConnections(open);
  const create = useCreateCatalog();
  const router = useRouter();
  const catalogHref = useCatalogHref();
  const { toast } = useToast();
  const nameError = touched && name.trim() === "" ? "Enter a catalog name." : null;
  const connectionError = touched && connection === "" ? "Pick a connection." : null;
  const databaseError = touched && database.trim() === "" ? "Enter the remote database." : null;
  const options = (connections.data ?? []).map((c) => ({ value: c.name ?? "", label: `${c.name ?? ""} (${c.connection_type ?? ""})` }));
  const noConnections = connections.isSuccess && options.length === 0;

  const close = (next: boolean) => {
    if (!next) {
      setName("");
      setConnection("");
      setDatabase("");
      setComment("");
      setTouched(false);
      create.reset();
    }
    onOpenChange(next);
  };

  const submit = () => {
    setTouched(true);
    if (name.trim() === "" || connection === "" || database.trim() === "") return;
    create.mutate(
      {
        name: name.trim(),
        comment: comment.trim() || undefined,
        connection_name: connection,
        options: { database: database.trim() },
      },
      {
        onSuccess: (catalog) => {
          toast({ title: `Foreign catalog ${catalog.name} created.`, description: "Its schemas are listed from the remote database." });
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
      title="Create foreign catalog"
      description="A read-only mirror of one database behind a connection. You become its owner; reads go through a SQL warehouse."
      dismissible={name === "" && connection === "" && database === "" && comment === ""}
      footer={
        <>
          <Button onClick={() => close(false)}>Cancel</Button>
          <Button variant="primary" loading={create.isPending} disabled={noConnections} onClick={submit}>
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
        <Field id="foreign-catalog-name" label="Name" error={nameError}>
          <Input id="foreign-catalog-name" value={name} onChange={(event) => setName(event.target.value)} aria-invalid={nameError ? true : undefined} />
        </Field>
        <Field
          id="foreign-catalog-connection"
          label="Connection"
          error={connectionError}
          hint={noConnections ? "No PostgreSQL or MySQL connection you can see. An account admin creates one under External data." : "PostgreSQL or MySQL."}
        >
          <Select
            id="foreign-catalog-connection"
            value={connection}
            onValueChange={setConnection}
            options={options}
            placeholder={connections.isPending ? "Loading connections…" : "Pick a connection"}
            disabled={noConnections}
          />
        </Field>
        <Field id="foreign-catalog-database" label="Database" error={databaseError} hint="The remote database to mirror.">
          <Input
            id="foreign-catalog-database"
            value={database}
            onChange={(event) => setDatabase(event.target.value)}
            aria-invalid={databaseError ? true : undefined}
          />
        </Field>
        <Field id="foreign-catalog-comment" label="Comment" hint="Optional.">
          <Textarea id="foreign-catalog-comment" rows={2} value={comment} onChange={(event) => setComment(event.target.value)} />
        </Field>
        {connections.error ? <ErrorBanner error={connections.error} /> : null}
        {create.error ? <ErrorBanner error={create.error} /> : null}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}

"use client";

import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Input, useToast } from "@/components/kit";
import { message } from "@/lib/api/errors";
import type { Mart } from "@/lib/api/types";
import { useCreateMart } from "./queries";
import { TablePicker, type TableChoice } from "./table-picker";

type Props = { open: boolean; onOpenChange: (open: boolean) => void; onCreated?: (mart: Mart) => void };

const NONE: TableChoice = { catalog: "", schema: "", table: "" };

/** Records a mart of a lake table and queues its serve_copy job (createMart). */
export function CreateMartDialog({ open, onOpenChange, onCreated }: Props) {
  const [source, setSource] = useState<TableChoice>(NONE);
  const [name, setName] = useState("");
  const [nameEdited, setNameEdited] = useState(false);
  const [touched, setTouched] = useState(false);
  const create = useCreateMart();
  const { toast } = useToast();
  const sourceError = touched && source.table === "" ? "Pick the source table." : null;
  const nameError = touched && name.trim() === "" ? "Enter the mart name." : null;

  const close = (next: boolean) => {
    if (!next) {
      setSource(NONE);
      setName("");
      setNameEdited(false);
      setTouched(false);
      create.reset();
    }
    onOpenChange(next);
  };

  const pick = (next: TableChoice) => {
    setSource(next);
    if (!nameEdited) setName(next.table);
  };

  const submit = () => {
    setTouched(true);
    if (source.table === "" || name.trim() === "") return;
    create.mutate(
      { name: name.trim(), source_table: `${source.catalog}.${source.schema}.${source.table}` },
      {
        onSuccess: (mart) => {
          toast({ title: message("job_queued"), description: `Copying ${mart.source_table} into mart ${mart.name}.` });
          close(false);
          onCreated?.(mart);
        },
      },
    );
  };

  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title="Create mart"
      description="Copies a lake table into the serving engine at its current snapshot. Later commits reach the mart on refresh."
      dismissible={source.catalog === ""}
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
        <TablePicker value={source} onChange={pick} error={sourceError} />
        <Field id="mart-name" label="Mart name" error={nameError} hint="The table name queries use; unique in this workspace.">
          <Input
            id="mart-name"
            value={name}
            autoComplete="off"
            onChange={(event) => {
              setName(event.target.value);
              setNameEdited(true);
            }}
            aria-invalid={nameError ? true : undefined}
          />
        </Field>
        {create.error ? <ErrorBanner error={create.error} /> : null}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}

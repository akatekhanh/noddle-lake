"use client";

import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Input, Select, useToast } from "@/components/kit";
import type { SyncedTableMode } from "@/lib/api/types";
import { useCreateSyncedTable } from "../queries";
import { LakeTablePicker, lakeTableName, NO_TABLE, type LakeTable } from "../shared/lake-table-picker";

const TARGET = /^([a-z_][a-z0-9_]*\.)?[a-z_][a-z0-9_]*$/;

const MODES: { value: SyncedTableMode; label: string; hint: string }[] = [
  { value: "SNAPSHOT", label: "Snapshot", hint: "Copies the table once, at its current snapshot." },
  { value: "TRIGGERED", label: "Triggered", hint: "Copies now; each refresh moves it to the table's latest snapshot." },
];

type Props = { instance: string; open: boolean; onOpenChange: (open: boolean) => void };

/** Copies a lake table into a Postgres table of the instance (needs MANAGE on the table, CAN_MANAGE here). */
export function CreateSyncedTableDialog({ instance, open, onOpenChange }: Props) {
  const [source, setSource] = useState<LakeTable>(NO_TABLE);
  const [target, setTarget] = useState("");
  const [mode, setMode] = useState<SyncedTableMode>("SNAPSHOT");
  const [touched, setTouched] = useState(false);
  const create = useCreateSyncedTable(instance);
  const { toast } = useToast();
  const targetName = target.trim() || source.table.toLowerCase();
  const sourceError = touched && !source.table ? "Pick the lake table to copy." : null;
  const targetError = touched && !TARGET.test(targetName) ? "Lowercase schema.table or table (a bare name means public)." : null;

  const close = (next: boolean) => {
    if (!next) {
      setSource(NO_TABLE);
      setTarget("");
      setMode("SNAPSHOT");
      setTouched(false);
      create.reset();
    }
    onOpenChange(next);
  };

  const submit = () => {
    setTouched(true);
    if (!source.table || !TARGET.test(targetName)) return;
    create.mutate(
      { source_table: lakeTableName(source), target_table: targetName, mode },
      {
        onSuccess: (table) => {
          toast({ title: `Syncing ${table.source_table} into ${table.target_table}.` });
          close(false);
        },
      },
    );
  };

  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title="Create synced table"
      description={`Into instance ${instance}. Every CAN_USE holder of the instance can read the copied rows.`}
      dismissible={!source.catalog && target === ""}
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
        <LakeTablePicker
          id="synced-source"
          label="Source"
          value={source}
          onChange={setSource}
          error={sourceError}
          hint="An Iceberg table with a snapshot and no row filter or column mask; you need MANAGE on it."
        />
        <Field id="synced-target" label="Postgres table" hint="schema.table, lowercase; a bare name goes to public." error={targetError}>
          <Input
            id="synced-target"
            autoComplete="off"
            placeholder={source.table ? source.table.toLowerCase() : "orders"}
            value={target}
            onChange={(event) => setTarget(event.target.value)}
            aria-invalid={targetError ? true : undefined}
          />
        </Field>
        <Field id="synced-mode" label="Mode" hint={MODES.find((m) => m.value === mode)?.hint}>
          <Select id="synced-mode" aria-label="Mode" value={mode} onValueChange={(value) => setMode(value as SyncedTableMode)} options={MODES} />
        </Field>
        {create.error ? <ErrorBanner error={create.error} /> : null}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}

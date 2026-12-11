"use client";

import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Input, useToast } from "@/components/kit";
import { useCreateChangeFeed } from "../queries";
import { LakeTablePicker, lakeTableName, NO_TABLE, type LakeTable } from "../shared/lake-table-picker";

const SOURCE = /^([A-Za-z_][A-Za-z0-9_]*\.)?[A-Za-z_][A-Za-z0-9_]*$/;

type Props = { instance: string; open: boolean; onOpenChange: (open: boolean) => void };

/** Feeds a Postgres table's changes into an existing lake table (CAN_MANAGE here, MODIFY on the target). */
export function CreateChangeFeedDialog({ instance, open, onOpenChange }: Props) {
  const [source, setSource] = useState("");
  const [target, setTarget] = useState<LakeTable>(NO_TABLE);
  const [touched, setTouched] = useState(false);
  const create = useCreateChangeFeed(instance);
  const { toast } = useToast();
  const sourceError = touched && !SOURCE.test(source.trim()) ? "Enter schema.table, or a bare table name for public." : null;
  const targetError = touched && !target.table ? "Pick the lake table to feed." : null;

  const close = (next: boolean) => {
    if (!next) {
      setSource("");
      setTarget(NO_TABLE);
      setTouched(false);
      create.reset();
    }
    onOpenChange(next);
  };

  const submit = () => {
    setTouched(true);
    if (!SOURCE.test(source.trim()) || !target.table) return;
    create.mutate(
      { source_table: source.trim(), target_table: lakeTableName(target) },
      {
        onSuccess: (feed) => {
          toast({ title: `Change feed from ${feed.source_table} created; the first run backfills existing rows.` });
          close(false);
        },
      },
    );
  };

  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title="Create change feed"
      description={`From instance ${instance}. Inserts, updates and deletes are applied to the lake table exactly once in effect; runs act as you.`}
      dismissible={source === "" && !target.catalog}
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
        <Field id="feed-source" label="Postgres source table" hint="schema.table with a primary key; a bare name means public." error={sourceError}>
          <Input
            id="feed-source"
            autoComplete="off"
            placeholder="public.orders"
            value={source}
            onChange={(event) => setSource(event.target.value)}
            aria-invalid={sourceError ? true : undefined}
          />
        </Field>
        <LakeTablePicker
          id="feed-target"
          label="Lake target"
          value={target}
          onChange={setTarget}
          error={targetError}
          hint="An existing lake table with the source's columns; you need MODIFY on it. One feed per lake table."
        />
        {create.error ? <ErrorBanner error={create.error} /> : null}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}

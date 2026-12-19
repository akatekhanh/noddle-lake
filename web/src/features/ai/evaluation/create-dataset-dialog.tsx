"use client";

import { useState } from "react";
import { Button, Dialog, Field, Input, SegmentedControl, useToast } from "@/components/kit";
import type { EvaluationDataset } from "@/lib/api/endpoints/ai-agents";
import { Refusal } from "../agents/refusal";
import { useCreateDataset } from "./queries";

type Mode = "create" | "register";

const NAME = /^[A-Za-z_][A-Za-z0-9_]*\.[A-Za-z_][A-Za-z0-9_]*\.[A-Za-z_][A-Za-z0-9_]*$/;

/** The error of a dataset table name, or null. */
export function tableError(table: string): string | null {
  const value = table.trim();
  if (value === "") return "Enter catalog.schema.table.";
  if (!NAME.test(value)) return "A full name: catalog.schema.table, letters, digits and _.";
  return null;
}

/**
 * Create an evaluation dataset: a new empty table with the evaluation
 * columns (CREATE TABLE on its schema), or an existing table with a string
 * request column registered by name (SELECT on it).
 */
export function CreateDatasetDialog({ open, onOpenChange, onCreated }: { open: boolean; onOpenChange: (open: boolean) => void; onCreated?: (dataset: EvaluationDataset) => void }) {
  const [mode, setMode] = useState<Mode>("create");
  const [table, setTable] = useState("");
  const [touched, setTouched] = useState(false);
  const create = useCreateDataset();
  const { toast } = useToast();
  const error = touched ? tableError(table) : null;
  const schema = table.trim().split(".").slice(0, 2).join(".") || "its schema";

  const close = (next: boolean) => {
    if (!next) {
      setTable("");
      setTouched(false);
      setMode("create");
      create.reset();
    }
    onOpenChange(next);
  };

  const submit = () => {
    setTouched(true);
    if (tableError(table)) return;
    create.mutate(
      { table: table.trim(), create: mode === "create" },
      {
        onSuccess: (dataset) => {
          toast({ title: mode === "create" ? `Dataset ${dataset.table} created.` : `Dataset ${dataset.table} registered.` });
          close(false);
          onCreated?.(dataset);
        },
      },
    );
  };

  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title="New dataset"
      description="Examples stay in the table, in the data plane; only its name is registered here."
      dismissible={table === ""}
      footer={
        <>
          <Button onClick={() => close(false)}>Cancel</Button>
          <Button variant="primary" loading={create.isPending} onClick={submit}>
            {mode === "create" ? "Create" : "Register"}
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
        <SegmentedControl
          aria-label="Dataset source"
          value={mode}
          onChange={setMode}
          options={[
            { value: "create", label: "New empty table" },
            { value: "register", label: "Existing table" },
          ]}
        />
        <Field
          id="dataset-table"
          label="Table"
          hint={
            mode === "create"
              ? "Created with request, expected_response, expected_facts, guidelines and source_trace_id columns; you own it. Needs CREATE TABLE on the schema."
              : "Needs a string request column; expected_response, expected_facts and guidelines are used when present. Needs SELECT on it."
          }
          error={error}
        >
          <Input id="dataset-table" className="font-mono" placeholder="main.agents.support_eval" value={table} aria-invalid={error ? true : undefined} onChange={(e) => setTable(e.target.value)} />
        </Field>
        {create.error ? (
          mode === "create" ? (
            <Refusal error={create.error} privilege="CREATE TABLE" securable={schema} ask="Ask the schema's owner or a catalog admin for it." />
          ) : (
            <Refusal error={create.error} privilege="SELECT" securable={table.trim()} ask="Ask the table's owner or a catalog admin for it." />
          )
        ) : null}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}

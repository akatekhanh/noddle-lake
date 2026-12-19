"use client";

import { useState } from "react";
import { Button, ErrorBanner, Field, Input, Select, SlideOver, useToast } from "@/components/kit";
import { useInstances } from "@/features/oltp/queries";
import type { FeatureTable } from "@/lib/api/endpoints/ai";
import type { DatabaseInstance } from "@/lib/api/types";
import type { CreateOnlineTable } from "./api";
import { useCreateOnlineTable } from "./queries";

type Props = { table: FeatureTable | null; onClose: () => void };

const MANAGES = new Set(["CAN_MANAGE", "IS_OWNER"]);
const POSTGRES_TABLE = /^([a-z_][a-z0-9_]{0,62}\.)?[a-z_][a-z0-9_]{0,62}$/;

/** Instances the caller may publish to: CAN_MANAGE (or ownership) and available. */
export function instanceOptions(instances: DatabaseInstance[]) {
  return instances.map((i) => {
    // An instance listed without caller_level is left to the server to decide.
    const manages = i.caller_level === undefined || MANAGES.has(i.caller_level ?? "");
    const reason = !manages ? "needs CAN_MANAGE" : i.state !== "AVAILABLE" ? i.state.toLowerCase() : undefined;
    return { value: i.name, label: i.name, disabled: reason !== undefined, hint: reason };
  });
}

/** The default Postgres table of a feature table: online.<schema>__<table>. */
export function defaultTarget(fullName: string): string {
  const [, schema = "", table = ""] = fullName.split(".");
  const name = `${schema}__${table}`.toLowerCase().replace(/[^a-z0-9_]/g, "_");
  return `online.${/^[0-9]/.test(name) ? `_${name}` : name}`.slice(0, 70);
}

/**
 * Publish a feature table online: a read-only synced table in a database
 * instance of this workspace (MANAGE on the table, CAN_MANAGE on the
 * instance). The first copy is queued; TRIGGERED tables refresh on demand.
 */
export function PublishOnline({ table, onClose }: Props) {
  return table ? <Panel table={table} onClose={onClose} /> : null;
}

function Panel({ table, onClose }: { table: FeatureTable; onClose: () => void }) {
  const instances = useInstances();
  const create = useCreateOnlineTable();
  const { toast } = useToast();
  const [instance, setInstance] = useState("");
  const [target, setTarget] = useState("");
  const [mode, setMode] = useState<NonNullable<CreateOnlineTable["mode"]>>("TRIGGERED");
  const [touched, setTouched] = useState(false);
  const options = instanceOptions(instances.data ?? []);
  const usable = options.some((o) => !o.disabled);
  const targetError = target.trim() !== "" && !POSTGRES_TABLE.test(target.trim()) ? "Lowercase schema.table: letters, digits and underscores." : undefined;
  const instanceError = touched && instance === "" ? "Pick a database instance." : undefined;

  const submit = () => {
    setTouched(true);
    if (instance === "" || targetError) return;
    const body: CreateOnlineTable = { feature_table: table.full_name, database_instance: instance, mode, ...(target.trim() ? { target_table: target.trim() } : {}) };
    create.mutate(body, {
      onSuccess: () => {
        toast({ title: `${table.full_name} is being published to ${instance}.` });
        onClose();
      },
    });
  };

  return (
    <SlideOver
      open
      onOpenChange={(open) => (open ? undefined : onClose())}
      title="Publish online"
      subtitle={`${table.full_name} as a read-only table in the workspace's operational Postgres, for feature serving endpoints.`}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" loading={create.isPending} disabled={!usable} onClick={submit}>
            Publish
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <Field
          id="online-instance"
          label="Database instance"
          hint={usable || instances.isPending ? "Needs CAN_MANAGE on the instance and MANAGE on the feature table." : "No instance you can manage here: ask for CAN_MANAGE on one, or create one under Databases."}
          error={instanceError}
        >
          <Select
            id="online-instance"
            aria-label="Database instance"
            value={instance}
            onValueChange={setInstance}
            placeholder={instances.isPending ? "Loading..." : options.length === 0 ? "No database instances" : "Pick an instance"}
            options={options}
          />
        </Field>
        <Field id="online-target" label="Postgres table (optional)" hint={`Default ${defaultTarget(table.full_name)}.`} error={targetError}>
          <Input id="online-target" autoComplete="off" placeholder={defaultTarget(table.full_name)} value={target} onChange={(e) => setTarget(e.target.value)} />
        </Field>
        <Field id="online-mode" label="Sync mode" hint="Triggered tables copy the newest snapshot when you refresh them; snapshot tables stay pinned.">
          <Select
            id="online-mode"
            aria-label="Sync mode"
            value={mode}
            onValueChange={(m) => setMode(m as typeof mode)}
            options={[
              { value: "TRIGGERED", label: "Triggered" },
              { value: "SNAPSHOT", label: "Snapshot" },
            ]}
          />
        </Field>
        {create.error ? <ErrorBanner error={create.error} /> : null}
      </div>
    </SlideOver>
  );
}

"use client";

import { Field, Input, Select, Textarea } from "@/components/kit";
import { useServingEndpoints } from "@/features/ai/queries";
import type { QaDefinition } from "../api";
import { useChatDefault, useQaWarehouses } from "../queries";

// A space's settings: title, description, the SQL warehouse answers run on
// (one the editor holds CAN_USE on; every asker needs CAN_USE too) and the
// chat endpoint (null: the workspace's chat default). Shared by the create
// dialog and the Data tab.

const NONE = "__none__";
const DEFAULT = "__default__";

export function SettingsFields({ def, onChange, idPrefix = "qa" }: { def: QaDefinition; onChange: (def: QaDefinition) => void; idPrefix?: string }) {
  const warehouses = useQaWarehouses();
  const endpoints = useServingEndpoints();
  const chatDefault = useChatDefault();
  const listed = warehouses.data ?? [];
  const current = def.warehouse_id ?? null;
  const warehouseOptions = [
    { value: NONE, label: "None" },
    ...listed.map((w) => ({ value: w.id, label: w.name, hint: w.state })),
    ...(current && !listed.some((w) => w.id === current) ? [{ value: current, label: current, hint: "not usable by you" }] : []),
  ];
  const named = def.chat_endpoint ?? null;
  const endpointList = endpoints.data ?? [];
  const endpointOptions = [
    { value: DEFAULT, label: "Workspace chat default", hint: chatDefault.data ?? (chatDefault.isSuccess ? "none set" : undefined) },
    ...endpointList.map((e) => ({ value: e.name, label: e.name, hint: e.caller_level === "CAN_QUERY" || e.caller_level === "CAN_MANAGE" ? undefined : "no CAN_QUERY" })),
    ...(named && !endpointList.some((e) => e.name === named) ? [{ value: named, label: named, hint: "not visible to you" }] : []),
  ];
  const id = (name: string) => `${idPrefix}-${name}`;
  return (
    <div className="flex flex-col gap-4">
      <Field id={id("title")} label="Title" required>
        <Input id={id("title")} value={def.title} maxLength={200} onChange={(e) => onChange({ ...def, title: e.target.value })} />
      </Field>
      <Field id={id("description")} label="Description" optional>
        <Textarea id={id("description")} rows={2} maxLength={2000} value={def.description ?? ""} onChange={(e) => onChange({ ...def, description: e.target.value || null })} />
      </Field>
      <div className="grid gap-4 sm:grid-cols-2">
        <Field
          id={id("warehouse")}
          label="SQL warehouse"
          hint={warehouses.isError ? "The warehouses could not be listed." : listed.length === 0 && !warehouses.isPending ? "You hold CAN_USE on no SQL warehouse of this workspace." : "Answers run here as the asker; askers need CAN_USE on it."}
        >
          <Select id={id("warehouse")} aria-label="SQL warehouse" value={current ?? NONE} onValueChange={(v) => onChange({ ...def, warehouse_id: v === NONE ? null : v })} options={warehouseOptions} />
        </Field>
        <Field id={id("endpoint")} label="Chat endpoint" optional hint="Askers need CAN_QUERY on it.">
          <Select id={id("endpoint")} aria-label="Chat endpoint" value={named ?? DEFAULT} onValueChange={(v) => onChange({ ...def, chat_endpoint: v === DEFAULT ? null : v })} options={endpointOptions} />
        </Field>
      </div>
    </div>
  );
}

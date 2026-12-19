"use client";

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { PenLine } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { Button, Checkbox, Dialog, EmptyState, ErrorBanner, Field, Select, Skeleton, Textarea, useToast } from "@/components/kit";
import { Hint } from "@/components/patterns";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { useServingEndpoints } from "@/features/ai/queries";
import type { Access } from "@/features/permissions/use-access";
import { useAiFunctionSettings } from "@/features/settings/ai-functions/queries";
import { updateTable } from "@/lib/api/endpoints/catalog";
import { listWarehouses } from "@/lib/api/endpoints/warehouse";
import { refreshAfterWrite } from "@/lib/api/query-client";
import type { TableInfo } from "@/lib/api/types";
import { streamChatCompletion } from "@/lib/gateway/ai-gateway";
import { catalogKeys } from "../../queries";
import { defaultEndpoint, draftEndpoints, rememberedEndpoint, rememberEndpoint } from "./endpoints";
import { acceptedBody, diffRows, draftMessages, parseDraft, TABLE_ROW, type DraftRow } from "./prompt";
import { readSamples } from "./samples";

type Props = { open: boolean; onOpenChange: (open: boolean) => void; table: TableInfo; fullName: string; access: Access };

/**
 * Draft descriptions: pick a chat endpoint the caller can query, optionally
 * add sample values (SELECT and a usable SQL warehouse), draft through the
 * AI gateway from the browser, then review the diff per column - accept,
 * edit or drop each line - and save the accepted text with updateTable.
 */
export function DraftDialog({ open, onOpenChange, table, fullName, access }: Props) {
  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      size="lg"
      icon={PenLine}
      title="Draft descriptions"
      description={`Propose a comment for ${fullName} and its columns from their names, types and current comments. Nothing is saved until you accept it.`}
    >
      {open ? <DraftBody table={table} fullName={fullName} access={access} onDone={() => onOpenChange(false)} /> : null}
    </Dialog>
  );
}

type Phase = { step: "setup" } | { step: "drafting"; note: string } | { step: "review"; rows: DraftRow[]; endpoint: string };

function DraftBody({ table, fullName, access, onDone }: Omit<Props, "open" | "onOpenChange"> & { onDone: () => void }) {
  const { workspace } = useWorkspaceRoute();
  const endpoints = useServingEndpoints();
  const settings = useAiFunctionSettings(workspace.id);
  const usable = useMemo(() => draftEndpoints(endpoints.data), [endpoints.data]);
  const preferred = defaultEndpoint(usable, [rememberedEndpoint(workspace.name), settings.data?.chat_endpoint]);
  const [picked, setPicked] = useState<string | null>(null);
  const endpoint = picked ?? preferred;
  const warehouses = useQuery({ queryKey: ["warehouses", "usable"], queryFn: listWarehouses, enabled: access.can.select });
  const warehouse = warehouses.data?.find((w) => w.state === "running") ?? warehouses.data?.[0];
  const [useSamples, setUseSamples] = useState(false);
  const [phase, setPhase] = useState<Phase>({ step: "setup" });
  const [failure, setFailure] = useState<unknown>(null);
  const abort = useRef<AbortController | null>(null);
  useEffect(() => () => abort.current?.abort(), []);

  const sampleBlock = !access.can.select
    ? `${access.missing("SELECT") ?? "Needs SELECT on this table."} Sample values are read with your own access.`
    : warehouses.isSuccess && !warehouse
      ? "Needs a SQL warehouse you can use (CAN_USE)."
      : null;

  const draft = async () => {
    if (!endpoint) return;
    setFailure(null);
    rememberEndpoint(workspace.name, endpoint);
    const controller = new AbortController();
    abort.current = controller;
    try {
      let samples: Record<string, string[]> | undefined;
      if (useSamples && !sampleBlock && warehouse) {
        setPhase({ step: "drafting", note: `Reading sample values on ${warehouse.name}...` });
        samples = await readSamples(workspace.name, warehouse.id, fullName);
      }
      setPhase({ step: "drafting", note: `Drafting with ${endpoint}...` });
      let answer = "";
      await streamChatCompletion(workspace.name, { model: endpoint, messages: draftMessages({ table, samples }), temperature: 0.2, max_tokens: 4000 }, (d) => (answer += d), controller.signal);
      if (controller.signal.aborted) return;
      setPhase({ step: "review", rows: diffRows(table, parseDraft(answer, table.columns ?? [])), endpoint });
    } catch (error) {
      if (controller.signal.aborted) return;
      setFailure(error);
      setPhase({ step: "setup" });
    }
  };

  if (phase.step === "review") return <Review rows={phase.rows} endpoint={phase.endpoint} fullName={fullName} table={table} onBack={() => setPhase({ step: "setup" })} onDone={onDone} />;

  const drafting = phase.step === "drafting";
  const noEndpoint = endpoints.isSuccess && usable.length === 0;
  return (
    <div className="flex flex-col gap-4">
      {failure ? <ErrorBanner error={failure} onDismiss={() => setFailure(null)} /> : null}
      {endpoints.isError ? <ErrorBanner error={endpoints.error} onRetry={() => void endpoints.refetch()} /> : null}
      <Field
        id="draft-endpoint"
        label="Serving endpoint"
        hint={noEndpoint ? "No chat endpoint you can query in this workspace. Ask for CAN_QUERY on one, or create one in Model serving." : "A chat endpoint you hold CAN_QUERY on. The prompt goes to it through this workspace's AI gateway."}
      >
        {endpoints.isPending ? (
          <Skeleton className="h-control w-full" />
        ) : (
          <Select
            id="draft-endpoint"
            aria-label="Serving endpoint"
            value={endpoint ?? ""}
            onValueChange={setPicked}
            disabled={noEndpoint || drafting}
            placeholder="Pick an endpoint"
            options={usable.map((e) => ({ value: e.name, label: e.name, hint: e.name === settings.data?.chat_endpoint ? "workspace default" : undefined }))}
          />
        )}
      </Field>
      <Hint label={sampleBlock ?? ""}>
        <span tabIndex={sampleBlock ? 0 : -1} className="block">
          <Checkbox
            id="draft-samples"
            label="Use sample values"
            hint={sampleBlock ?? `Adds up to 3 values per column from a ${20}-row sample read on ${warehouse?.name ?? "a SQL warehouse"} with your access (row filters and masks apply).`}
            checked={useSamples && !sampleBlock}
            disabled={Boolean(sampleBlock) || drafting}
            onChange={(e) => setUseSamples(e.target.checked)}
          />
        </span>
      </Hint>
      <div className="flex items-center justify-end gap-2 border-t border-border pt-3">
        {drafting ? (
          <p role="status" className="mr-auto text-xs text-muted">
            {phase.note}
          </p>
        ) : null}
        <Button variant="ghost" onClick={drafting ? () => (abort.current?.abort(), setPhase({ step: "setup" })) : onDone}>
          {drafting ? "Stop" : "Cancel"}
        </Button>
        <Button variant="primary" icon={PenLine} onClick={() => void draft()} disabled={!endpoint || drafting} loading={drafting}>
          Draft
        </Button>
      </div>
    </div>
  );
}

function Review({ rows, endpoint, fullName, table, onBack, onDone }: { rows: DraftRow[]; endpoint: string; fullName: string; table: TableInfo; onBack: () => void; onDone: () => void }) {
  const client = useQueryClient();
  const { toast } = useToast();
  const [accepted, setAccepted] = useState<Set<string>>(() => new Set(rows.map((r) => r.key)));
  const [edits, setEdits] = useState<Record<string, string>>({});
  const body = acceptedBody(rows, accepted, edits);
  const count = (body?.columns?.length ?? 0) + (body?.comment !== undefined ? 1 : 0);
  const save = useMutation({
    mutationFn: () => updateTable(fullName, body!),
    onSuccess: async () => {
      toast({ title: count === 1 ? `Saved 1 description on ${fullName}.` : `Saved ${count} descriptions on ${fullName}.` });
      await Promise.all([refreshAfterWrite(client, catalogKeys.table(fullName)), refreshAfterWrite(client, catalogKeys.tables(table.catalog_name, table.schema_name))]);
      onDone();
    },
  });
  const toggle = (key: string, on: boolean) =>
    setAccepted((prev) => {
      const next = new Set(prev);
      if (on) next.add(key);
      else next.delete(key);
      return next;
    });

  if (rows.length === 0) {
    return (
      <div className="flex flex-col gap-3">
        <EmptyState kind="no-data" compact title="Nothing to change" description={`The draft from ${endpoint} matches the current comments.`} />
        <div className="flex justify-end gap-2 border-t border-border pt-3">
          <Button variant="ghost" onClick={onBack}>
            Draft again
          </Button>
          <Button variant="primary" onClick={onDone}>
            Close
          </Button>
        </div>
      </div>
    );
  }
  return (
    <div className="flex flex-col gap-3">
      {save.error ? <ErrorBanner error={save.error} onDismiss={() => save.reset()} /> : null}
      <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-muted">
        <span>
          {rows.length === 1 ? "1 change proposed" : `${rows.length} changes proposed`} by {endpoint}. Review each line; edit the text before saving if needed.
        </span>
        <span className="flex gap-2">
          <button type="button" className="font-medium text-accent hover:underline" onClick={() => setAccepted(new Set(rows.map((r) => r.key)))}>
            Accept all
          </button>
          <button type="button" className="font-medium text-accent hover:underline" onClick={() => setAccepted(new Set())}>
            Clear
          </button>
        </span>
      </div>
      <ul aria-label="Proposed descriptions" className="flex max-h-[50dvh] flex-col divide-y divide-border overflow-y-auto rounded-md border border-border">
        {rows.map((row) => (
          <li key={row.key} className="flex flex-col gap-1.5 px-3 py-2.5">
            <Checkbox
              id={`draft-accept-${row.key === TABLE_ROW ? "table" : row.key}`}
              checked={accepted.has(row.key)}
              onChange={(e) => toggle(row.key, e.target.checked)}
              label={
                <span className="flex flex-wrap items-baseline gap-x-2">
                  <span className={row.key === TABLE_ROW ? "font-medium text-ink" : "ident text-ink"}>{row.key === TABLE_ROW ? `Table ${fullName}` : row.label}</span>
                  {row.type ? <span className="text-2xs text-muted">{row.type}</span> : null}
                </span>
              }
            />
            <p className="pl-5.5 text-xs text-muted">
              <span className="caps mr-1.5">Now</span>
              {row.current ? <del className="decoration-muted">{row.current}</del> : <span className="italic">No comment</span>}
            </p>
            <div className="pl-5.5">
              <Textarea
                rows={2}
                aria-label={row.key === TABLE_ROW ? "Proposed table comment" : `Proposed comment of ${row.label}`}
                value={edits[row.key] ?? row.proposed}
                disabled={!accepted.has(row.key)}
                onChange={(e) => setEdits((prev) => ({ ...prev, [row.key]: e.target.value }))}
              />
            </div>
          </li>
        ))}
      </ul>
      <div className="flex items-center justify-end gap-2 border-t border-border pt-3">
        <span className="mr-auto text-xs text-muted">Saved with your MODIFY on the table, as one change.</span>
        <Button variant="ghost" onClick={onBack} disabled={save.isPending}>
          Draft again
        </Button>
        <Button variant="primary" onClick={() => save.mutate()} disabled={!body || save.isPending} loading={save.isPending}>
          {count === 1 ? "Save 1 description" : `Save ${count} descriptions`}
        </Button>
      </div>
    </div>
  );
}

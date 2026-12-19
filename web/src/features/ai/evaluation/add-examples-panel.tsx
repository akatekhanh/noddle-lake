"use client";

import { useQueries } from "@tanstack/react-query";
import { useState } from "react";
import { Button, DataTable, EmptyState, Field, Select, SkeletonRows, SlideOver, Textarea, useToast, type Column } from "@/components/kit";
import { GatedButton, LockedState } from "@/components/patterns";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { useHoldsCheck } from "@/features/permissions/queries";
import type { EvaluationDataset, EvaluationExample } from "@/lib/api/endpoints/ai-agents";
import { formatAbsolute } from "@/lib/format";
import { agentExchange, isAgentRoot } from "../agents/agent-trace";
import { Refusal, isRefusal } from "../agents/refusal";
import { useServingEndpoints } from "../queries";
import { getTrace, type TraceSummary } from "../serving/gateway-client";
import { traceKeys, useTraces } from "../serving/trace-queries";
import { formatSpanDuration } from "../serving/waterfall";
import { useAppendRows } from "./queries";

/** Most traces turned into examples at once. */
export const MAX_PICKED = 50;
const WEEK = 7 * 86_400_000;

type Props = { dataset: EvaluationDataset | null; onClose: () => void };

/** The examples to append: one per loaded trace with a request; the expected answer as edited (empty: none). */
export function examplesOf(loaded: { traceId: string; request: string | null }[], expected: Record<string, string>): EvaluationExample[] {
  return loaded
    .filter((t) => t.request)
    .map((t) => ({ request: t.request!, expected_response: expected[t.traceId]?.trim() || null, source_trace_id: t.traceId }));
}

/**
 * Add examples to a dataset from an endpoint's agent runs: pick traces, take
 * each run's question and answer from its respond span, edit the expected
 * answer (the answer by default) and append them to the dataset's table
 * through the AI gateway as you (MODIFY on the table).
 */
export function AddExamplesPanel({ dataset, onClose }: Props) {
  return (
    <SlideOver open={dataset !== null} onOpenChange={(open) => (open ? null : onClose())} title="Add examples from traces" subtitle={dataset?.table} width="xl" expandable dirty>
      {dataset ? <Body key={dataset.id} dataset={dataset} onDone={onClose} /> : null}
    </SlideOver>
  );
}

const traceColumns: Column<TraceSummary>[] = [
  { id: "start", header: "Started", cell: (t) => <span className="text-xs whitespace-nowrap">{formatAbsolute(t.start_time_us / 1000)}</span> },
  { id: "root", header: "Run", flex: true, cell: (t) => <span className="text-xs break-all">{t.root_span}</span> },
  { id: "duration", header: "Duration", numeric: true, cell: (t) => formatSpanDuration(t.duration_ms) },
  { id: "caller", header: "Caller", cell: (t) => <span className="text-xs break-all">{t.principal ?? "-"}</span>, hideBelow: "md" },
];

function Body({ dataset, onDone }: { dataset: EvaluationDataset; onDone: () => void }) {
  const { workspace } = useWorkspaceRoute();
  const endpoints = useServingEndpoints();
  const withTraces = (endpoints.data ?? []).filter((e) => e.config.inference_table?.enabled);
  const [endpoint, setEndpoint] = useState("");
  const name = endpoint || withTraces[0]?.name || "";
  const traces = useTraces(name, WEEK, false, name !== "");
  const runs = (traces.data ?? []).filter((t) => isAgentRoot(t.root_span));
  const [picked, setPicked] = useState<string[]>([]);
  const [expected, setExpected] = useState<Record<string, string>>({});
  const { holds: canModify, checking } = useHoldsCheck("table", dataset.table, "MODIFY");
  const append = useAppendRows();
  const { toast } = useToast();

  const loadedQueries = useQueries({
    queries: picked.map((traceId) => ({
      queryKey: traceKeys.trace(workspace.id, name, traceId),
      queryFn: () => getTrace(workspace.name, name, traceId),
      staleTime: 5 * 60_000,
      retry: false,
    })),
  });
  const loaded = picked.flatMap((traceId, i) => {
    const data = loadedQueries[i]?.data;
    return data ? [{ traceId, ...agentExchange(data.spans) }] : [];
  });
  const loading = loadedQueries.some((q) => q.isPending);
  const rows = examplesOf(loaded, Object.fromEntries(loaded.map((t) => [t.traceId, expected[t.traceId] ?? t.response ?? ""])));

  const pick = (keys: string[]) => {
    setPicked(keys.slice(0, MAX_PICKED));
  };

  const submit = () => {
    if (rows.length === 0 || !canModify) return;
    append.mutate(
      { table: dataset.table, rows },
      {
        onSuccess: (queued) => {
          toast({ title: `${queued} example${queued === 1 ? "" : "s"} queued for ${dataset.table}; they are written within seconds.` });
          onDone();
        },
      },
    );
  };

  return (
    <div className="flex flex-col gap-4">
      <Field id="examples-endpoint" label="Endpoint" hint="Endpoints with an inference table; their traces are read as you (SELECT on the traces table).">
        <Select
          id="examples-endpoint"
          aria-label="Endpoint"
          value={name}
          placeholder={withTraces.length === 0 ? "No endpoint records traces" : "Pick an endpoint"}
          onValueChange={(value) => {
            setEndpoint(value);
            setPicked([]);
          }}
          options={withTraces.map((e) => ({ value: e.name, label: e.name }))}
        />
      </Field>
      {isRefusal(traces.error, "PERMISSION_DENIED") ? (
        <LockedState compact privilege="SELECT" securable={`${name}'s traces table`} ask="Ask the endpoint's creator, who owns its inference tables, or a catalog admin." />
      ) : (
        <DataTable
          aria-label="Agent runs"
          urlPrefix="ex_"
          density="compact"
          columns={traceColumns}
          rows={name ? traces.data && runs : []}
          rowKey={(t) => t.trace_id}
          selection={{ selected: picked, onChange: pick }}
          error={traces.error}
          onRetry={() => void traces.refetch()}
          empty={<EmptyState kind="no-data" compact title="No agent runs in the last 7 days" description="Runs of an agent endpoint appear here a few seconds after they finish." />}
        />
      )}
      <p className="text-xs text-muted">
        {picked.length} of at most {MAX_PICKED} picked. Only agent runs carry a question and an answer.
      </p>
      {picked.length > 0 ? (
        <section aria-label="Examples" className="flex flex-col gap-3">
          <h3 className="text-xs font-semibold text-ink">Examples</h3>
          {loading ? <SkeletonRows rows={2} /> : null}
          {loaded.map((t) => (
            <div key={t.traceId} className="flex flex-col gap-1.5 rounded-md border border-border p-2.5">
              <span className="font-mono text-[11px] text-muted">{t.traceId}</span>
              {t.request ? (
                <>
                  <p className="text-[13px] whitespace-pre-wrap text-ink">{t.request}</p>
                  <Textarea
                    aria-label={`Expected answer for ${t.traceId}`}
                    rows={3}
                    value={expected[t.traceId] ?? t.response ?? ""}
                    placeholder="Expected answer (optional)"
                    onChange={(e) => setExpected((all) => ({ ...all, [t.traceId]: e.target.value }))}
                  />
                </>
              ) : (
                <p className="text-xs text-muted">No question recorded in this trace; it is left out.</p>
              )}
            </div>
          ))}
        </section>
      ) : null}
      {append.error ? <Refusal error={append.error} privilege="MODIFY" securable={dataset.table} ask="Rows are written as you. Ask the table's owner or a catalog admin for MODIFY." /> : null}
      <div className="flex justify-end gap-2">
        <Button onClick={onDone}>Cancel</Button>
        <GatedButton allowed={canModify} checking={checking} reason={`Needs MODIFY on ${dataset.table}.`} variant="primary" loading={append.isPending} disabled={rows.length === 0} onClick={submit}>
          Append {rows.length} example{rows.length === 1 ? "" : "s"}
        </GatedButton>
      </div>
    </div>
  );
}

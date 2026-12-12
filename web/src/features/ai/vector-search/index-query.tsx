"use client";

import { useMutation, useQuery } from "@tanstack/react-query";
import { Search } from "lucide-react";
import { useState } from "react";
import { Button, Card, DataTable, EmptyState, ErrorBanner, Field, Input, type Column } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { catalogKeys } from "@/features/catalog/queries";
import type { VectorIndex } from "@/lib/api/endpoints/ai";
import { getTable } from "@/lib/api/endpoints/catalog";
import { queryVectorIndex, type VectorQuery } from "@/lib/gateway/ai-gateway";

type ResultRow = { key: string; cells: unknown[] };

export function validateQuery(text: string, numResults: string): string | null {
  if (text.trim() === "") return "Type what to search for.";
  const n = numResults.trim();
  if (!/^\d+$/.test(n) || Number(n) < 1 || Number(n) > 100) return "Results must be a whole number from 1 to 100.";
  return null;
}

function cellText(value: unknown, column: string): string {
  if (value === null || value === undefined) return "null";
  if (typeof value === "number" && /score|distance/i.test(column)) return value.toFixed(4);
  return typeof value === "object" ? JSON.stringify(value) : String(value);
}

/**
 * Similarity query over one index (queryVectorIndex through the AI gateway,
 * SELECT on the index): query text, the columns to return and how many rows.
 * Rows come straight from the data plane and are kept only on this page.
 */
export function IndexQuery({ index }: { index: VectorIndex }) {
  const { workspace } = useWorkspaceRoute();
  const source = useQuery({ queryKey: catalogKeys.table(index.source_table), queryFn: () => getTable(index.source_table) });
  const [text, setText] = useState("");
  const [numResults, setNumResults] = useState("10");
  const [picked, setPicked] = useState<string[]>([]);
  const [error, setError] = useState<string | null>(null);
  const run = useMutation({ mutationFn: (query: VectorQuery) => queryVectorIndex(workspace.name, index.name, query) });
  const columns = (source.data?.columns ?? []).map((c) => c.name ?? "").filter(Boolean);

  const submit = () => {
    const problem = validateQuery(text, numResults);
    setError(problem);
    if (problem) return;
    run.mutate({ query_text: text.trim(), num_results: Number(numResults), ...(picked.length > 0 ? { columns: picked } : {}) });
  };

  const result = run.data;
  const resultColumns: Column<ResultRow>[] = (result?.columns ?? []).map((name, i) => ({
    id: `c${i}`,
    header: name,
    numeric: /score|distance/i.test(name),
    flex: i === 1 && !/score/i.test(name),
    cell: (row) => <span className="break-words">{cellText(row.cells[i], name)}</span>,
  }));
  const rows: ResultRow[] | undefined = result?.rows.map((cells, i) => ({ key: String(i), cells }));

  return (
    <div className="flex flex-col gap-4">
      <Card title="Query" description="Nearest rows to the text, with their similarity score. Needs SELECT on the index.">
        <form
          className="flex flex-col gap-3"
          onSubmit={(event) => {
            event.preventDefault();
            submit();
          }}
        >
          <Field id="vq-text" label="Query text" error={error}>
            <Input id="vq-text" value={text} placeholder="refund policy for annual plans" onChange={(e) => setText(e.target.value)} />
          </Field>
          <fieldset className="flex flex-col gap-1">
            <legend className="mb-1 text-xs font-medium text-foreground">Columns to return</legend>
            {columns.length === 0 ? (
              <p className="text-xs text-muted">{source.isPending ? "Loading the source table's columns..." : "All columns (the source table's columns could not be read)."}</p>
            ) : (
              <div className="flex flex-wrap gap-x-4 gap-y-1">
                {columns.map((name) => (
                  <label key={name} className="flex items-center gap-1.5 text-[13px] text-foreground">
                    <input
                      type="checkbox"
                      className="accent-accent"
                      checked={picked.includes(name)}
                      onChange={(e) => setPicked((p) => (e.target.checked ? [...p, name] : p.filter((c) => c !== name)))}
                    />
                    <span className="font-mono text-xs">{name}</span>
                  </label>
                ))}
              </div>
            )}
            <p className="text-xs text-muted">None picked returns every column; results carry only the columns asked for.</p>
          </fieldset>
          <div className="flex flex-wrap items-end justify-between gap-3">
            <Field id="vq-n" label="Results">
              <Input id="vq-n" inputMode="numeric" className="w-24" value={numResults} onChange={(e) => setNumResults(e.target.value)} />
            </Field>
            <Button type="submit" variant="primary" icon={Search} loading={run.isPending}>
              Search
            </Button>
          </div>
        </form>
      </Card>
      {run.error ? <ErrorBanner error={run.error} /> : null}
      {result ? (
        <Card title="Results" description={`${result.rows.length} row${result.rows.length === 1 ? "" : "s"}, nearest first.`} flush>
          <DataTable
            aria-label="Query results"
            urlPrefix="vq_"
            columns={resultColumns}
            rows={rows}
            rowKey={(row) => row.key}
            empty={<EmptyState kind="no-matches" compact description="No rows matched." />}
          />
        </Card>
      ) : null}
    </div>
  );
}

"use client";

import { Database } from "lucide-react";
import { useState } from "react";
import { PageHeader } from "@/components/kit";
import type { Mart } from "@/lib/api/types";
import { SqlEditor } from "./editor/sql-editor";
import { MartsPane } from "./marts/marts-pane";
import { useRunQuery } from "./queries";
import { ResultsPanel, type ExecutedQuery } from "./results/results-panel";

/**
 * Full-bleed SQL workbench: marts pane on the left (stacked on top on
 * phones), editor and results on the right. Queries go from the browser to
 * the query gateway with a data token (data_paths.dashboard_query).
 */
export function SqlWorkbench() {
  const [sql, setSql] = useState("");
  const [executed, setExecuted] = useState<ExecutedQuery | null>(null);
  const run = useRunQuery();

  const execute = (text = sql) => {
    const started = performance.now();
    run.mutate(text, { onSuccess: (result) => setExecuted({ sql: text, elapsedMs: performance.now() - started, result }) });
  };

  const queryMart = (mart: Mart) => {
    const text = `SELECT * FROM ${mart.target_table} LIMIT 100`;
    setSql(text);
    execute(text);
  };

  return (
    <div className="flex min-h-full flex-col md:flex-row">
      <aside aria-label="Marts pane" className="shrink-0 border-b border-parchment bg-parchment/25 md:w-72 md:border-r md:border-b-0">
        <div className="max-h-64 overflow-y-auto md:sticky md:top-0 md:h-dvh md:max-h-none">
          <MartsPane onQuery={queryMart} />
        </div>
      </aside>
      <div className="flex min-w-0 flex-1 flex-col gap-4 px-4 py-5 sm:px-6">
        <PageHeader title="SQL" icon={Database} description="Query served marts. Rows come straight from the query gateway, checked against your SELECT privileges." />
        <SqlEditor value={sql} onChange={setSql} onRun={() => execute()} running={run.isPending} />
        <ResultsPanel running={run.isPending} error={run.error} executed={executed} />
      </div>
    </div>
  );
}

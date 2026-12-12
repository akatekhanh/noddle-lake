"use client";

import { Database } from "lucide-react";
import { useRef } from "react";
import { PageHeader } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import type { Mart } from "@/lib/api/types";
import { SqlEditor } from "./editor/sql-editor";
import { MartsPane } from "./marts/marts-pane";
import { useInvalidateWarehouses, useWarehouses } from "./queries";
import { ResultsPanel } from "./results/results-panel";
import { useStatementRuns } from "./run/use-statement-runs";
import { SchemaBrowser } from "./schema/schema-browser";
import { QueryTabStrip } from "./tabs/query-tab-strip";
import { MARTS_TARGET, useQueryTabs } from "./tabs/query-tabs-store";
import { resolveTarget, TargetBar } from "./warehouse/target-bar";

/**
 * Full-bleed SQL editor: catalog tree and marts on the left (stacked on top
 * on phones), query tabs, target bar, editor and results on the right.
 * Statements go from the browser to the query gateway of the workspace's
 * data plane with a data token - on a SQL warehouse (executeStatement), or
 * over marts in the serving engine (runServingQuery). Results never pass
 * through the control plane (data_paths.dashboard_query).
 */
export function SqlWorkbench() {
  const { workspace } = useWorkspaceRoute();
  const warehouses = useWarehouses();
  const invalidateWarehouses = useInvalidateWarehouses();
  const tabs = useQueryTabs(workspace.id);
  const runner = useStatementRuns(workspace.name, invalidateWarehouses);
  const editor = useRef<HTMLTextAreaElement>(null);

  const tab = tabs.active;
  const target = resolveTarget(tab, warehouses.data);
  const warehouse = warehouses.data?.find((w) => w.id === target);
  const run = runner.runs[tab.id];
  const running = run?.phase === "running";
  // Until the warehouse list is in, resolveTarget would fall back to marts: wait instead.
  const targetKnown = tab.target === MARTS_TARGET || warehouses.data !== undefined || warehouses.isError;

  /** Runs `text` on `explicit`, or on the tab's target once it is known. */
  const execute = (text: string, explicit?: string) => {
    if (explicit === undefined && !targetKnown) return;
    const on = explicit ?? target;
    if (on === MARTS_TARGET) {
      void runner.runMarts(tab.id, text);
      return;
    }
    void runner.runWarehouse(tab.id, {
      warehouse_id: on,
      statement: text,
      ...(tab.catalog ? { catalog: tab.catalog } : {}),
      ...(tab.schema ? { schema: tab.schema } : {}),
    });
  };

  const queryMart = (mart: Mart) => {
    const text = `SELECT * FROM ${mart.target_table} LIMIT 100`;
    tabs.update(tab.id, { sql: text, target: MARTS_TARGET });
    execute(text, MARTS_TARGET);
  };

  const insert = (text: string) => {
    const element = editor.current;
    const start = element?.selectionStart ?? tab.sql.length;
    const end = element?.selectionEnd ?? tab.sql.length;
    tabs.update(tab.id, { sql: `${tab.sql.slice(0, start)}${text}${tab.sql.slice(end)}` });
    requestAnimationFrame(() => {
      element?.focus();
      element?.setSelectionRange(start + text.length, start + text.length);
    });
  };

  const close = (id: string) => {
    runner.forget(id);
    tabs.close(id);
  };

  const marts = target === MARTS_TARGET;
  return (
    <div className="flex min-h-full flex-col md:flex-row">
      <aside aria-label="Side panel" className="shrink-0 border-b border-border bg-subtle md:w-72 md:border-r md:border-b-0">
        <div className="max-h-72 overflow-y-auto md:sticky md:top-0 md:h-dvh md:max-h-none">
          <SchemaBrowser onInsert={insert} />
          <MartsPane onQuery={queryMart} />
        </div>
      </aside>
      <div className="flex min-w-0 flex-1 flex-col gap-3 px-4 py-5 sm:px-6">
        <PageHeader
          title="SQL"
          icon={Database}
          description="Run read-only SQL on a SQL warehouse, or over served marts. Rows come straight from your data plane's query gateway, checked against your privileges."
        />
        <QueryTabStrip
          tabs={tabs.tabs}
          active={tab.id}
          running={(id) => runner.runs[id]?.phase === "running"}
          onSelect={tabs.select}
          onClose={close}
          onAdd={() => tabs.add({ target: tab.target, catalog: tab.catalog, schema: tab.schema })}
        />
        <TargetBar tab={tab} target={target} warehouses={warehouses.data} onChange={(patch) => tabs.update(tab.id, patch)} />
        <SqlEditor
          key={tab.id}
          textareaRef={editor}
          value={tab.sql}
          onChange={(sql) => tabs.update(tab.id, { sql })}
          onRun={(text) => execute(text)}
          onCancel={run?.kind === "warehouse" ? () => void runner.cancel(tab.id) : undefined}
          running={running}
          ready={targetKnown}
          defaults={{ catalog: marts ? "" : tab.catalog, schema: marts ? "" : tab.schema }}
          cancelling={run?.cancelling}
          placeholder={marts ? "SELECT * FROM my_mart LIMIT 100" : "SELECT * FROM catalog.schema.table LIMIT 100"}
          hint={
            marts
              ? "One SELECT over this workspace's marts, read-only. Row filters and column masks apply."
              : "One read-only statement; tables need USE CATALOG, USE SCHEMA and SELECT, and policy-protected tables are read through their marts."
          }
        />
        <ResultsPanel run={run} warehouse={warehouse} />
      </div>
    </div>
  );
}

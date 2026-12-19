"use client";

import { useQueryClient } from "@tanstack/react-query";
import { Database } from "lucide-react";
import { useRouter, useSearchParams } from "next/navigation";
import { useEffect, useRef } from "react";
import { PageHeader } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { useSqlAssistant } from "./assistant/use-sql-assistant";
import { SqlEditor, type SqlEditorHandle } from "./editor/sql-editor";
import { useInvalidateWarehouses, useMarts, useWarehouses } from "./queries";
import { statementErrorView } from "./results/query-error";
import { ResultsPanel } from "./results/results-panel";
import { useStatementRuns } from "./run/use-statement-runs";
import { SchemaBrowser } from "./schema/schema-browser";
import { QueryTabStrip } from "./tabs/query-tab-strip";
import { MARTS_TARGET, useQueryTabs } from "./tabs/query-tabs-store";
import { sampleStatement } from "./table-sample";
import { resolveTarget, TargetBar } from "./warehouse/target-bar";

/**
 * Full-bleed SQL editor: the catalog tree on the left (a sheet on phones),
 * query tabs, target bar, editor and results on the right. Marts have their
 * own area; their "Query in SQL editor" opens /sql?mart=<name>, which lands
 * here as a new tab on the serving target.
 * Statements go from the browser to the query gateway of the workspace's
 * data plane with a data token - on a SQL warehouse (executeStatement), or
 * over marts in the serving engine (runServingQuery). Results never pass
 * through the control plane (data_paths.dashboard_query).
 * The SQL assistant (Cmd+I, assistant/) is a side panel on the right: it
 * talks to the AI gateway and proposes SQL that runs only on a click.
 */
export function SqlWorkbench() {
  const { workspace, root } = useWorkspaceRoute();
  const router = useRouter();
  const params = useSearchParams();
  const warehouses = useWarehouses();
  const invalidateWarehouses = useInvalidateWarehouses();
  const tabs = useQueryTabs(workspace.id);
  const runner = useStatementRuns(workspace.name, invalidateWarehouses);
  const editor = useRef<SqlEditorHandle>(null);
  const client = useQueryClient();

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

  // ?mart=<name> (from the Marts area): a new tab querying that mart on the serving target, once.
  const martParam = params.get("mart");
  const opened = useRef<string | null>(null);
  const { add } = tabs;
  const { runMarts } = runner;
  useEffect(() => {
    if (!martParam || opened.current === martParam) return;
    opened.current = martParam;
    const text = `select * from ${martParam} limit 100`;
    const id = add({ title: martParam, sql: text, target: MARTS_TARGET });
    void runMarts(id, text);
    router.replace(`${root}/sql`);
  }, [martParam, add, runMarts, router, root]);

  // ?table=<catalog.schema.table> (from the Catalog explorer): a new tab with a
  // sample query on the current target, not run - the caller picks the warehouse.
  // A metric view opens on its first dimension and measure (table-sample).
  const tableParam = params.get("table");
  const openedTable = useRef<string | null>(null);
  useEffect(() => {
    if (!tableParam || openedTable.current === tableParam) return;
    openedTable.current = tableParam;
    const [catalog, schema, name] = tableParam.split(".");
    router.replace(`${root}/sql`);
    void sampleStatement(client, tableParam).then((sql) => add({ title: name ?? tableParam, sql, ...(catalog && schema ? { catalog, schema } : {}) }));
  }, [tableParam, add, router, root, client]);

  /** Inserts at the editor's cursor; while the editor is still loading, at the end. */
  const insert = (text: string) => {
    if (!editor.current?.insert(text)) tabs.update(tab.id, { sql: `${tab.sql}${text}` });
  };

  /** A new tab reading `fullName` on the current target, not run (the schema browser's Query). */
  const query = (fullName: string) => {
    const [catalog, schema, name] = fullName.split(".");
    const target = tab.target === MARTS_TARGET ? null : tab.target;
    void sampleStatement(client, fullName).then((sql) => add({ title: name ?? fullName, sql, target, ...(catalog && schema ? { catalog, schema } : {}) }));
  };

  const close = (id: string) => {
    runner.forget(id);
    tabs.close(id);
  };

  /** Runs an assistant proposal in a new tab on the current target (the user's click). */
  const runNew = (sql: string) => {
    const id = add({ title: "Assistant", sql, target: tab.target, catalog: tab.catalog, schema: tab.schema });
    if (!targetKnown) return;
    if (target === MARTS_TARGET) void runner.runMarts(id, sql);
    else void runner.runWarehouse(id, { warehouse_id: target, statement: sql, ...(tab.catalog ? { catalog: tab.catalog } : {}), ...(tab.schema ? { schema: tab.schema } : {}) });
  };
  const failed = run?.phase === "failed" ? statementErrorView(run.error) : null;
  const assistant = useSqlAssistant({
    editor,
    tabId: tab.id,
    sql: tab.sql,
    catalog: tab.catalog,
    schema: tab.schema,
    lastError: failed ? `${failed.title}: ${failed.detail}` : null,
    onReplaceAll: (sql) => tabs.update(tab.id, { sql }),
    onRun: runNew,
  });

  const marts = target === MARTS_TARGET;
  // Mart names complete on the serving target (marts are not in the catalog tree).
  const martList = useMarts(marts);
  return (
    <div className="flex min-h-full flex-col md:flex-row">
      <aside aria-label="Side panel" className="shrink-0 bg-subtle md:w-72 md:border-r md:border-border">
        <div className="md:sticky md:top-0 md:h-dvh md:overflow-y-auto">
          <SchemaBrowser onInsert={insert} onQuery={query} />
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
          editorRef={editor}
          value={tab.sql}
          onChange={(sql) => tabs.update(tab.id, { sql })}
          onRun={(text) => execute(text)}
          onSelect={assistant.onSelect}
          onExplain={assistant.explain}
          actions={assistant.toggle}
          onCancel={run?.kind === "warehouse" ? () => void runner.cancel(tab.id) : undefined}
          running={running}
          ready={targetKnown}
          defaults={marts ? { catalog: "", schema: "", marts: martList.data?.map((m) => m.target_table) ?? [] } : { catalog: tab.catalog, schema: tab.schema }}
          cancelling={run?.cancelling}
          placeholder={marts ? "SELECT * FROM my_mart LIMIT 100" : "SELECT * FROM catalog.schema.table LIMIT 100"}
          hint={
            marts
              ? "One SELECT over this workspace's marts, read-only. Row filters and column masks apply."
              : "One read-only statement; tables need USE CATALOG, USE SCHEMA and SELECT, and policy-protected tables are read through their marts."
          }
        />
        <ResultsPanel run={run} warehouse={warehouse} onFix={assistant.fix} />
      </div>
      {assistant.panel}
    </div>
  );
}

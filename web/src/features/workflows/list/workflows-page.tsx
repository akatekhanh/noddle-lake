"use client";

import { Plus, Workflow as WorkflowIcon } from "lucide-react";
import Link from "next/link";
import { useRouter } from "next/navigation";
import { useState } from "react";
import { Card, DataTable, PageBody, PageHeader, Toolbar } from "@/components/kit";
import { FilterChips, FilterTiles, ListEmpty, useListShortcuts } from "@/components/patterns";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import type { WorkflowSummary, WorkflowTriggerKind } from "@/lib/api/endpoints/workflows";
import { includesText } from "@/lib/format";
import { useUrlState } from "@/lib/url-state";
import { TRIGGER_LABEL } from "../model";
import { useWorkflows } from "../queries";
import { RunNowDialog } from "../shared/run-now-dialog";
import { workflowActions, workflowColumns } from "./workflow-columns";
import { inView, parseView, VIEW_LABEL, WORKFLOW_VIEWS } from "./workflow-views";

const linkClass = "inline-flex h-8 items-center gap-1.5 rounded-md bg-accent px-3 text-[13px] font-medium text-surface hover:bg-accent-strong active:bg-accent-strong";
const TRIGGERS: WorkflowTriggerKind[] = ["manual", "cron", "table_update"];

/**
 * /w/<workspace>/workflows: the workflows the caller may view. Tiles count
 * them by health (?view=), chips filter by trigger (?trigger=), the filter
 * box matches name, owner and id (?q=). Each row shows the newest runs as a
 * strip plus quick actions (Run now from CAN_MANAGE_RUN, pause/resume from
 * CAN_MANAGE). `n` creates, `/` focuses the filter.
 */
export function WorkflowsPage() {
  const { root } = useWorkspaceRoute();
  const router = useRouter();
  const { get, patch } = useUrlState();
  const [running, setRunning] = useState<string | null>(null);
  useListShortcuts({ onNew: () => router.push(`${root}/workflows/new`) });
  const workflows = useWorkflows();
  const filter = get("q") ?? "";
  const view = parseView(get("view"));
  const trigger = TRIGGERS.find((t) => t === get("trigger")) ?? null;
  const all = workflows.data;
  const rows = all?.filter(
    (w: WorkflowSummary) =>
      (filter === "" || includesText(w.name, filter) || includesText(w.owner, filter) || includesText(w.id, filter)) &&
      (!view || inView(w, view)) &&
      (!trigger || w.trigger_kind === trigger),
  );
  const create = (
    <Link href={`${root}/workflows/new`} className={linkClass} aria-keyshortcuts="n">
      <Plus aria-hidden className="size-3.5" />
      Create workflow
    </Link>
  );
  const count = (match: (w: WorkflowSummary) => boolean) => (all ? all.filter(match).length : undefined);

  return (
    <PageBody>
      <PageHeader
        title="Workflows"
        icon={WorkflowIcon}
        description="Tasks chained into a DAG, started by hand, on a schedule or when a table changes. Every task runs as the workflow's run-as principal."
        actions={create}
      />
      <FilterTiles
        aria-label="Workflows by health"
        value={view}
        onChange={(next) => patch({ view: next, page: null })}
        tiles={[
          { value: null, label: "All workflows", count: all?.length },
          ...WORKFLOW_VIEWS.map((v) => ({ value: v, label: VIEW_LABEL[v], count: count((w) => inView(w, v)), alert: v === "failing" })),
        ]}
      />
      <Toolbar search={{ value: filter, onChange: (value) => patch({ q: value, page: null }), placeholder: "Filter by name, owner or id" }}>
        <FilterChips<WorkflowTriggerKind>
          aria-label="Trigger"
          value={trigger}
          onChange={(next) => patch({ trigger: next, page: null })}
          options={TRIGGERS.map((t) => ({ value: t, label: TRIGGER_LABEL[t], count: count((w) => w.trigger_kind === t) }))}
        />
      </Toolbar>
      <Card flush>
        <DataTable
          aria-label="Workflows"
          columns={workflowColumns(root)}
          rowActions={(w) => workflowActions(w, setRunning)}
          rows={rows}
          rowKey={(w) => w.id}
          error={workflows.error}
          onRetry={() => void workflows.refetch()}
          onRowClick={(w) => router.push(`${root}/workflows/${w.id}`)}
          defaultSort={{ id: "name", desc: false }}
          empty={
            <ListEmpty
              filtered={Boolean(filter || view || trigger)}
              noun="workflows"
              onClear={() => patch({ q: null, view: null, trigger: null, page: null })}
              description="Create a workflow to chain SQL and refresh tasks on a schedule."
              action={create}
            />
          }
        />
      </Card>
      <RunNowDialog workflowId={running} onClose={() => setRunning(null)} />
    </PageBody>
  );
}

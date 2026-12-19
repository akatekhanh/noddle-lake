"use client";

import { GitBranch, RefreshCw, ThumbsDown, ThumbsUp } from "lucide-react";
import { Button, Card, Checkbox, DataTable, EmptyState, type Column } from "@/components/kit";
import { LockedState } from "@/components/patterns";
import { useDrawer } from "@/features/catalog/shared/use-detail-tab";
import type { ServingEndpoint } from "@/lib/api/endpoints/ai";
import type { TraceAssessment } from "@/lib/api/endpoints/ai-agents";
import { formatAbsolute } from "@/lib/format";
import { useUrlState } from "@/lib/url-state";
import { isAgentRoot } from "../agents/agent-trace";
import { isRefusal } from "../agents/refusal";
import type { TraceSummary } from "../serving/gateway-client";
import { MAX_TRACES, useTraces } from "../serving/trace-queries";
import { formatSpanDuration } from "../serving/waterfall";
import { latestLabels } from "./label";
import { useAssessments } from "./queries";
import { TraceReview } from "./trace-review";

const REVIEW_DRAWER = "review:";
const WEEK = 7 * 86_400_000;

export type QueueRow = TraceSummary & { label: TraceAssessment | null };

/** The queue: agent runs of the endpoint, each with its newest label (null: still to label); `unlabeledOnly` hides labeled ones. */
export function queueRows(traces: readonly TraceSummary[] | undefined, assessments: readonly TraceAssessment[] | undefined, unlabeledOnly: boolean): QueueRow[] | undefined {
  if (!traces) return undefined;
  const latest = latestLabels(assessments);
  return traces
    .filter((t) => isAgentRoot(t.root_span))
    .map((t) => ({ ...t, label: latest.get(t.trace_id) ?? null }))
    .filter((t) => !unlabeledOnly || t.label === null);
}

/** The assessments table next to the traces table: <catalog>.<schema>.<prefix>_assessments. */
export function assessmentsTable(endpoint: ServingEndpoint): string {
  const t = endpoint.config.inference_table;
  return t?.catalog && t.schema && t.table_prefix ? `${t.catalog}.${t.schema}.${t.table_prefix}_assessments` : "the endpoint's assessments table";
}

function LabelCell({ label }: { label: TraceAssessment | null }) {
  if (!label) return <span className="text-xs text-muted">To label</span>;
  const Icon = label.rating === "up" ? ThumbsUp : ThumbsDown;
  return (
    <span className="inline-flex items-center gap-1 text-xs" aria-label={`Labeled ${label.rating === "up" ? "good" : "bad"} by ${label.labeler}`}>
      <Icon aria-hidden className={label.rating === "up" ? "size-3.5 text-ink" : "size-3.5 text-destructive"} />
      <span className="break-all text-foreground">{label.labeler}</span>
    </span>
  );
}

const columns: Column<QueueRow>[] = [
  { id: "start", header: "Started", cell: (t) => <span className="text-xs whitespace-nowrap">{formatAbsolute(t.start_time_us / 1000)}</span>, sortValue: (t) => t.start_time_us },
  { id: "caller", header: "Caller", flex: true, cell: (t) => <span className="text-xs break-all">{t.principal ?? "-"}</span>, flags: (t) => ((t.error_count ?? 0) > 0 ? ["errors"] : []) },
  { id: "duration", header: "Duration", numeric: true, cell: (t) => formatSpanDuration(t.duration_ms), sortValue: (t) => t.duration_ms, hideBelow: "sm" },
  { id: "label", header: "Label", cell: (t) => <LabelCell label={t.label} />, sortValue: (t) => (t.label ? 1 : 0) },
];

/**
 * The review queue of an agent endpoint: its runs of the last 7 days read
 * from the traces table as the reviewer (SELECT), each marked labeled when
 * the assessments table holds a label for it. A run opens in a slide-over.
 */
export function QueueTab({ endpoint, canQuery }: { endpoint: ServingEndpoint; canQuery: boolean }) {
  const { get, patch } = useUrlState();
  const { drawer, open, close } = useDrawer();
  const enabled = endpoint.config.inference_table?.enabled === true;
  const traces = useTraces(endpoint.name, WEEK, false, enabled);
  const assessments = useAssessments(endpoint.name, enabled);
  const unlabeledOnly = get("unlabeled") === "1";
  // No assessments table yet (before the first label) reads as no labels.
  const labels = isRefusal(assessments.error, "PERMISSION_DENIED") ? undefined : assessments.data;
  const rows = queueRows(traces.data, labels, unlabeledOnly);
  const openId = drawer?.startsWith(REVIEW_DRAWER) ? drawer.slice(REVIEW_DRAWER.length) : null;
  const tracesTable = endpoint.inference_tables?.traces_table ?? "this endpoint's traces table";

  if (!enabled || isRefusal(traces.error, "FAILED_PRECONDITION")) {
    return (
      <Card>
        <EmptyState
          kind="no-permission"
          icon={GitBranch}
          title="This endpoint records no traces"
          description="Its inference table is off, so there are no runs to review and labels cannot be stored. Someone with CAN_MANAGE on the endpoint can enable it in Model serving, Inference table."
        />
      </Card>
    );
  }
  if (isRefusal(traces.error, "PERMISSION_DENIED")) {
    return (
      <Card>
        <LockedState privilege="SELECT" securable={tracesTable} ask={`Runs are read from that table as you. Ask its owner (${endpoint.creator}, the endpoint's creator) or a catalog admin for SELECT.`} />
      </Card>
    );
  }

  return (
    <>
      {isRefusal(assessments.error, "PERMISSION_DENIED") ? (
        <LockedState compact privilege="SELECT" securable={assessmentsTable(endpoint)} ask="Without it the queue cannot show which runs are labeled; you can still label them." />
      ) : null}
      <Card
        flush
        title="Queue"
        count={rows?.length}
        description={`Agent runs of the last 7 days, newest first, up to ${MAX_TRACES}.`}
        actions={
          <div className="flex items-center gap-2">
            <Checkbox id="review-unlabeled" label="To label only" checked={unlabeledOnly} onChange={(e) => patch({ unlabeled: e.target.checked ? "1" : null }, "replace")} />
            <Button size="sm" icon={RefreshCw} iconOnly aria-label="Refresh queue" loading={traces.isFetching} onClick={() => void Promise.all([traces.refetch(), assessments.refetch()])} />
          </div>
        }
      >
        <DataTable
          aria-label="Review queue"
          urlPrefix="rq_"
          columns={columns}
          rows={rows}
          rowKey={(t) => t.trace_id}
          error={traces.error}
          onRetry={() => void traces.refetch()}
          onRowClick={(t) => open(`${REVIEW_DRAWER}${t.trace_id}`)}
          activeKey={openId}
          empty={
            <EmptyState
              kind="no-data"
              compact
              title={unlabeledOnly ? "Nothing left to label" : "No runs in the last 7 days"}
              description="Runs appear a few seconds after callers chat with the agent; use the Chat tab to make some."
            />
          }
        />
      </Card>
      <TraceReview endpoint={endpoint.name} traceId={openId} canQuery={canQuery} assessments={labels} onClose={close} />
    </>
  );
}

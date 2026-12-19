"use client";

import { GitBranch, RefreshCw, Send } from "lucide-react";
import { Button, Card, Checkbox, DataTable, EmptyState, Select, type Column } from "@/components/kit";
import { LockedState } from "@/components/patterns";
import { useDrawer } from "@/features/catalog/shared/use-detail-tab";
import type { ServingEndpoint } from "@/lib/api/endpoints/ai";
import { isApiError } from "@/lib/api/errors";
import { formatAbsolute, formatCount } from "@/lib/format";
import { useUrlState } from "@/lib/url-state";
import { useAiGatewayUrl } from "../queries";
import { tracesUrl, type TraceSummary } from "./gateway-client";
import { TOKEN_PLACEHOLDER } from "../gateway/sdk-snippet";
import { MAX_TRACES, TRACE_WINDOWS, useTraces } from "./trace-queries";
import { TraceWaterfall } from "./trace-waterfall";
import { formatSpanDuration } from "./waterfall";

const TRACE_DRAWER = "trace:";
const DEFAULT_WINDOW = TRACE_WINDOWS[1].value;

export function traceDrawer(traceId: string): string {
  return `${TRACE_DRAWER}${traceId}`;
}

/** The OpenTelemetry exporter settings that send an app's spans to this endpoint's traces table. */
export function otelSnippet(url: string): string {
  return [
    `OTEL_EXPORTER_OTLP_TRACES_ENDPOINT=${url}`,
    "OTEL_EXPORTER_OTLP_TRACES_PROTOCOL=http/json",
    `OTEL_EXPORTER_OTLP_TRACES_HEADERS=Authorization=Bearer ${TOKEN_PLACEHOLDER}`,
  ].join("\n");
}

const columns: Column<TraceSummary>[] = [
  { id: "start", header: "Started", cell: (t) => <span className="text-xs whitespace-nowrap">{formatAbsolute(t.start_time_us / 1000)}</span>, sortValue: (t) => t.start_time_us },
  {
    id: "root",
    header: "Root span",
    flex: true,
    cell: (t) => (t.root_span ? <span className="font-medium break-all text-ink">{t.root_span}</span> : <span className="text-muted">No root span received</span>),
    flags: (t) => t.sources ?? [],
  },
  { id: "duration", header: "Duration", numeric: true, cell: (t) => formatSpanDuration(t.duration_ms), sortValue: (t) => t.duration_ms },
  { id: "spans", header: "Spans", numeric: true, cell: (t) => formatCount(t.span_count), sortValue: (t) => t.span_count, hideBelow: "sm" },
  {
    id: "errors",
    header: "Errors",
    numeric: true,
    cell: (t) => ((t.error_count ?? 0) > 0 ? <span className="font-medium text-destructive">{formatCount(t.error_count ?? 0)}</span> : <span className="text-muted">0</span>),
    sortValue: (t) => t.error_count ?? 0,
  },
  { id: "principal", header: "Caller", cell: (t) => <span className="text-xs break-all">{t.principal ?? "-"}</span>, sortValue: (t) => t.principal ?? "", hideBelow: "md" },
];

/**
 * Traces of one endpoint (phase 13), read from its traces table on the AI
 * gateway as the caller (SELECT on the table): a list filtered by time
 * window and errors, each opening a span waterfall; and how to send an
 * app's own spans so they join the gateway's.
 */
export function TracesTab({ endpoint, canManage, onOpenInference }: { endpoint: ServingEndpoint; canManage: boolean; onOpenInference: () => void }) {
  const { get, patch } = useUrlState();
  const { drawer, open, close } = useDrawer();
  const windowMs = Number(get("traces_window")) || DEFAULT_WINDOW;
  const errorsOnly = get("traces_errors") === "1";
  const enabled = endpoint.config.inference_table?.enabled === true;
  const traces = useTraces(endpoint.name, windowMs, errorsOnly, enabled);
  const tracesTable = endpoint.inference_tables?.traces_table ?? null;
  const openId = drawer?.startsWith(TRACE_DRAWER) ? drawer.slice(TRACE_DRAWER.length) : null;
  const refusal = isApiError(traces.error) ? traces.error.code : null;

  const notEnabled = (
    <EmptyState
      kind="no-data"
      icon={GitBranch}
      title="Traces are off for this endpoint"
      description={
        canManage
          ? "Enable the inference table and the gateway records a trace for every request, with any spans your app sends."
          : "Someone with CAN_MANAGE on this endpoint can enable them in Inference table."
      }
      action={
        <Button size="sm" onClick={onOpenInference}>
          Open Inference table
        </Button>
      }
    />
  );

  if (!enabled || refusal === "FAILED_PRECONDITION") return <div className="flex flex-col gap-4">{notEnabled}</div>;

  return (
    <div className="flex flex-col gap-4">
      {refusal === "PERMISSION_DENIED" ? (
        <LockedState
          privilege="SELECT"
          securable={tracesTable ?? "this endpoint's traces table"}
          ask={`Traces are read from that table as you. Ask its owner (${endpoint.creator}, the endpoint's creator) or a catalog admin for SELECT.`}
        />
      ) : (
        <Card
          title="Traces"
          icon={GitBranch}
          count={traces.data?.length}
          description={`Newest first, up to ${MAX_TRACES}. Read from ${tracesTable ?? "the endpoint's traces table"} as you.`}
          actions={
            <div className="flex flex-wrap items-center gap-2">
              <Checkbox id="traces-errors-only" label="Errors only" checked={errorsOnly} onChange={(e) => patch({ traces_errors: e.target.checked ? "1" : null }, "replace")} />
              <Select
                size="sm"
                aria-label="Time window"
                className="w-36"
                value={String(windowMs)}
                onValueChange={(value) => patch({ traces_window: Number(value) === DEFAULT_WINDOW ? null : value }, "replace")}
                options={TRACE_WINDOWS.map((w) => ({ value: String(w.value), label: w.label }))}
              />
              <Button size="sm" icon={RefreshCw} iconOnly aria-label="Refresh traces" loading={traces.isFetching} onClick={() => void traces.refetch()} />
            </div>
          }
          flush
        >
          <DataTable
            aria-label="Traces"
            urlPrefix="tr_"
            columns={columns}
            rows={traces.data}
            rowKey={(t) => t.trace_id}
            error={traces.error}
            onRetry={() => void traces.refetch()}
            onRowClick={(t) => open(traceDrawer(t.trace_id))}
            activeKey={openId}
            empty={
              <EmptyState
                kind="no-data"
                compact
                title={errorsOnly ? "No traces with errors" : "No traces in this window"}
                description="Traces appear a few seconds after requests reach the endpoint."
              />
            }
          />
        </Card>
      )}
      <SendTraces endpoint={endpoint.name} />
      <TraceWaterfall endpoint={endpoint.name} traceId={openId} onClose={close} />
    </div>
  );
}

function SendTraces({ endpoint }: { endpoint: string }) {
  const url = tracesUrl(useAiGatewayUrl(), endpoint);
  return (
    <Card title="Send traces" icon={Send} description="Spans from your app's OpenTelemetry SDK join the gateway's under the same trace when the request carries a traceparent header.">
      <div className="flex flex-col gap-2">
        <pre aria-label="OpenTelemetry exporter settings" className="overflow-x-auto rounded-md bg-subtle p-3 font-mono text-xs leading-5 text-foreground">
          {otelSnippet(url)}
        </pre>
        <p className="text-xs text-muted">OTLP over HTTP with JSON only (protobuf is refused). Use a token issued to you or a service principal with CAN_QUERY on the endpoint.</p>
      </div>
    </Card>
  );
}

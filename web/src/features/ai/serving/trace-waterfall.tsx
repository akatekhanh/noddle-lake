"use client";

import { GitBranch } from "lucide-react";
import { useState } from "react";
import { Chip, cn, EmptyState, ErrorBanner, KeyValueList, SkeletonRows, SlideOver } from "@/components/kit";
import { formatAbsolute } from "@/lib/format";
import type { TraceSpan } from "./gateway-client";
import { useTrace } from "./trace-queries";
import { formatSpanDuration, layoutWaterfall, sortedAttributes, type WaterfallRow } from "./waterfall";

type Props = { endpoint: string; traceId: string | null; onClose: () => void };

const INDENT_PX = 12;

/** Bar colour: errors in the destructive token, gateway spans in accent, client spans muted. */
function barClass(row: WaterfallRow<TraceSpan>): string {
  if (row.error) return "bg-destructive";
  return row.span.source === "client" ? "bg-muted" : "bg-accent";
}

/**
 * One trace as a span waterfall in a slide-over: rows indented by depth,
 * one bar per span placed on the trace's time axis, its duration beside
 * it. Selecting a span shows its attributes and events below.
 */
export function TraceWaterfall({ endpoint, traceId, onClose }: Props) {
  return (
    <SlideOver
      open={traceId !== null}
      onOpenChange={(open) => (open ? null : onClose())}
      title={traceId ? `Trace ${traceId.slice(0, 12)}` : "Trace"}
      subtitle={traceId ? <span className="font-mono text-xs break-all">{traceId}</span> : null}
      icon={GitBranch}
      width="xl"
      expandable
    >
      {traceId ? <TraceBody key={traceId} endpoint={endpoint} traceId={traceId} /> : null}
    </SlideOver>
  );
}

/** The waterfall and span details of one trace, without the slide-over (also used by the review app). */
export function TraceBody({ endpoint, traceId }: { endpoint: string; traceId: string }) {
  const trace = useTrace(endpoint, traceId);
  const [selected, setSelected] = useState<string | null>(null);
  if (trace.error) return <ErrorBanner error={trace.error} onRetry={() => void trace.refetch()} />;
  if (!trace.data) return <SkeletonRows rows={6} />;
  const { rows, startUs, totalMs } = layoutWaterfall(trace.data.spans);
  if (rows.length === 0) return <EmptyState kind="no-data" compact title="No spans" description="This trace holds no spans yet; spans can arrive a few seconds after the request." />;
  const active = rows.find((r) => r.span.span_id === selected) ?? rows[0]!;
  const errors = rows.filter((r) => r.error).length;

  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-muted">
        <span>Started {formatAbsolute(startUs / 1000)}</span>
        <span>Duration {formatSpanDuration(totalMs)}</span>
        <span>
          {rows.length} span{rows.length === 1 ? "" : "s"}
        </span>
        {errors > 0 ? <span className="font-medium text-destructive">{errors} with errors</span> : null}
        <span className="flex items-center gap-1">
          <span aria-hidden className="size-2 rounded-sm bg-accent" /> gateway
        </span>
        <span className="flex items-center gap-1">
          <span aria-hidden className="size-2 rounded-sm bg-muted" /> client
        </span>
        <span className="flex items-center gap-1">
          <span aria-hidden className="size-2 rounded-sm bg-destructive" /> error
        </span>
      </div>
      <ul aria-label="Span waterfall" className="flex flex-col overflow-hidden rounded-md border border-border">
        {rows.map((row) => {
          const isActive = row.span.span_id === active.span.span_id;
          return (
            <li key={row.span.span_id} className="border-b border-border last:border-b-0">
              <button
                type="button"
                aria-current={isActive ? "true" : undefined}
                aria-label={`${row.span.name}, ${formatSpanDuration(row.durationMs)}${row.error ? ", error" : ""}`}
                onClick={() => setSelected(row.span.span_id)}
                className={cn(
                  "grid w-full grid-cols-[minmax(0,2fr)_minmax(0,3fr)] items-center gap-3 px-3 py-1.5 text-left hover:bg-subtle",
                  isActive && "bg-accent-soft hover:bg-accent-soft",
                )}
              >
                <span className="flex min-w-0 items-center gap-1.5" style={{ paddingLeft: `${row.depth * INDENT_PX}px` }}>
                  <span className={cn("truncate text-xs", row.error ? "font-medium text-destructive" : "text-foreground")} title={row.span.name}>
                    {row.span.name}
                  </span>
                  {row.span.service_name ? <span className="hidden truncate text-xs text-muted md:inline">{row.span.service_name}</span> : null}
                </span>
                <span className="flex min-w-0 items-center gap-2">
                  <span className="relative h-2.5 min-w-0 flex-1 rounded-sm bg-subtle">
                    <span className={cn("absolute inset-y-0 rounded-sm", barClass(row))} style={{ left: `${row.offsetPct}%`, width: `${row.widthPct}%` }} />
                  </span>
                  <span className="w-16 shrink-0 text-right text-xs text-muted tabular-nums">{formatSpanDuration(row.durationMs)}</span>
                </span>
              </button>
            </li>
          );
        })}
      </ul>
      <SpanDetails row={active} />
    </div>
  );
}

function SpanDetails({ row }: { row: WaterfallRow<TraceSpan> }) {
  const { span } = row;
  const attributes = sortedAttributes(span.attributes);
  const events = span.events ?? [];
  return (
    <section aria-label="Span details" className="flex flex-col gap-3 rounded-md border border-border p-3">
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-[13px] font-semibold break-all text-ink">{span.name}</span>
        {span.kind ? <Chip size="sm">{span.kind}</Chip> : null}
        {span.source ? <Chip size="sm" tone="outline">{span.source}</Chip> : null}
        {span.status ? (
          <Chip size="sm" tone={span.status === "ERROR" ? "neutral" : "outline"}>
            {span.status}
          </Chip>
        ) : null}
      </div>
      {row.error && span.status_message ? <p className="text-xs text-destructive">{span.status_message}</p> : null}
      <KeyValueList
        items={[
          { label: "Starts at", value: `+${formatSpanDuration(row.startMs)}` },
          { label: "Duration", value: formatSpanDuration(row.durationMs) },
          { label: "Span id", value: span.span_id, mono: true },
          { label: "Parent", value: span.parent_span_id ?? "-", mono: true },
          { label: "Service", value: span.service_name ?? "-", hidden: !span.service_name },
        ]}
      />
      <div className="flex flex-col gap-1">
        <h3 className="text-xs font-medium text-foreground">Attributes</h3>
        {attributes.length === 0 ? (
          <p className="text-xs text-muted">None.</p>
        ) : (
          <dl aria-label="Span attributes" className="grid grid-cols-1 gap-x-4 gap-y-1 sm:grid-cols-[minmax(0,14rem)_minmax(0,1fr)]">
            {attributes.map(([key, value]) => (
              <div key={key} className="contents">
                <dt className="font-mono text-xs break-all text-muted">{key}</dt>
                <dd className="font-mono text-xs break-all text-foreground">{value}</dd>
              </div>
            ))}
          </dl>
        )}
      </div>
      <div className="flex flex-col gap-1">
        <h3 className="text-xs font-medium text-foreground">Events</h3>
        {events.length === 0 ? (
          <p className="text-xs text-muted">None.</p>
        ) : (
          <ul aria-label="Span events" className="flex flex-col gap-1.5">
            {events.map((event, i) => {
              const { name, attributes: eventAttributes, ...rest } = event as { name?: unknown; attributes?: Record<string, unknown> } & Record<string, unknown>;
              const pairs = [...sortedAttributes(eventAttributes), ...sortedAttributes(rest)];
              return (
                <li key={i} className="rounded-md bg-subtle p-2">
                  <span className="text-xs font-medium text-ink">{typeof name === "string" ? name : `Event ${i + 1}`}</span>
                  {pairs.length > 0 ? (
                    <span className="mt-0.5 block font-mono text-xs break-all text-muted">{pairs.map(([k, v]) => `${k}=${v}`).join("  ")}</span>
                  ) : null}
                </li>
              );
            })}
          </ul>
        )}
      </div>
    </section>
  );
}

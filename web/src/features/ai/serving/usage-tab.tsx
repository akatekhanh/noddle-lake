"use client";

import { useState } from "react";
import { ErrorBanner, Select, Skeleton, StatTile } from "@/components/kit";
import type { ServingEndpoint, UsageBucket } from "@/lib/api/endpoints/ai";
import { formatCount, formatDuration } from "@/lib/format";
import { useServingUsage } from "../queries";
import { TimeSeriesChart, type SeriesPoint } from "../shared/time-series-chart";

// Usage of one endpoint (getServingEndpointUsage, M1 counts only - no
// payloads): totals as stat tiles, then requests, tokens, errors and p95
// latency as small multiples over the same time axis.

export const USAGE_WINDOWS = [
  { value: 3_600_000, label: "Last hour" },
  { value: 86_400_000, label: "Last 24 hours" },
  { value: 7 * 86_400_000, label: "Last 7 days" },
] as const;

function timeFormatter(windowMs: number) {
  return (at: number) =>
    windowMs > 86_400_000
      ? new Date(at).toLocaleString(undefined, { month: "short", day: "2-digit", hour: "2-digit" })
      : new Date(at).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
}

function series(buckets: UsageBucket[], pick: (b: UsageBucket) => number | undefined): SeriesPoint[] {
  return buckets.flatMap((b) => {
    const value = pick(b);
    return b.start === undefined || value === undefined ? [] : [{ at: b.start, value }];
  });
}

export type UsageTotals = { requests: number; tokens: number; errors: number; p95: number | null };

export function usageTotals(buckets: UsageBucket[]): UsageTotals {
  const sum = (pick: (b: UsageBucket) => number | undefined) => buckets.reduce((n, b) => n + (pick(b) ?? 0), 0);
  const p95s = buckets.map((b) => b.p95_ms).filter((v): v is number => typeof v === "number");
  return {
    requests: sum((b) => b.requests),
    tokens: sum((b) => (b.input_tokens ?? 0) + (b.output_tokens ?? 0)),
    errors: sum((b) => b.errors),
    p95: p95s.length > 0 ? Math.max(...p95s) : null,
  };
}

export function UsageTab({ endpoint }: { endpoint: ServingEndpoint }) {
  const [windowMs, setWindowMs] = useState<number>(USAGE_WINDOWS[1].value);
  const [now] = useState(() => Date.now());
  const usage = useServingUsage(endpoint.name, windowMs, now);
  const buckets = [...(usage.data ?? [])].sort((a, b) => (a.start ?? 0) - (b.start ?? 0));
  const totals = usageTotals(buckets);
  const formatTime = timeFormatter(windowMs);
  const at = (point: SeriesPoint) => buckets.find((b) => b.start === point.at);
  const count = (v: number) => formatCount(Math.round(v));

  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="text-xs text-muted">
          Counts reported by the AI gateway. Prompts and answers are never part of usage{endpoint.config.usage_tracking === false ? "; usage tracking is off for this endpoint" : ""}.
        </p>
        <Select
          size="sm"
          aria-label="Window"
          className="w-40"
          value={String(windowMs)}
          onValueChange={(value) => setWindowMs(Number(value))}
          options={USAGE_WINDOWS.map((w) => ({ value: String(w.value), label: w.label }))}
        />
      </div>
      {usage.error ? <ErrorBanner error={usage.error} onRetry={() => void usage.refetch()} /> : null}
      <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
        <StatTile label="Requests" value={count(totals.requests)} loading={usage.isPending} />
        <StatTile label="Tokens" value={count(totals.tokens)} hint="input and output" loading={usage.isPending} />
        <StatTile label="Errors" value={count(totals.errors)} hint={totals.requests > 0 ? `${((totals.errors / totals.requests) * 100).toFixed(1)}% of requests` : undefined} loading={usage.isPending} />
        <StatTile label="p95 latency" value={totals.p95 === null ? "-" : formatDuration(totals.p95)} hint="worst bucket" loading={usage.isPending} />
      </div>
      {usage.isPending ? (
        <Skeleton className="h-40 w-full" />
      ) : (
        <section aria-label="Usage over time" className="grid gap-3 md:grid-cols-2">
          <TimeSeriesChart label="Requests" points={series(buckets, (b) => b.requests)} format={count} formatTime={formatTime} />
          <TimeSeriesChart
            label="Tokens"
            points={series(buckets, (b) => (b.input_tokens ?? 0) + (b.output_tokens ?? 0))}
            format={count}
            formatTime={formatTime}
            details={(p) => [`${count(at(p)?.input_tokens ?? 0)} in`, `${count(at(p)?.output_tokens ?? 0)} out`]}
          />
          <TimeSeriesChart label="Errors" points={series(buckets, (b) => b.errors)} format={count} formatTime={formatTime} />
          <TimeSeriesChart label="p95 latency" points={series(buckets, (b) => b.p95_ms)} format={(v) => formatDuration(v)} formatTime={formatTime} details={(p) => {
              const p50 = at(p)?.p50_ms;
              return p50 === undefined ? [] : [`p50 ${formatDuration(p50)}`];
            }} />
        </section>
      )}
    </div>
  );
}

"use client";

import { Activity, AlertTriangle, Coins, Network, Timer } from "lucide-react";
import Link from "next/link";
import { useState } from "react";
import { Card, Chip, DataTable, EmptyState, ErrorBanner, PageBody, PageHeader, StatTile, type Column } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import type { ServingEndpoint, UsageBucket } from "@/lib/api/endpoints/ai";
import { formatCount, formatDuration } from "@/lib/format";
import { useProviderConnections, useServingEndpoints, useUsageSummaries } from "../queries";
import { gatewaySummary } from "../serving/gateway-form";
import { servingHref } from "../serving/serving-page";
import { usageTotals, type UsageTotals } from "../serving/usage-tab";
import { ServingStatePill } from "../shared/state";
import { SdkSnippet } from "./sdk-snippet";

export type Row = { endpoint: ServingEndpoint; usage: UsageTotals | null };

function count(usage: UsageTotals | null, pick: (u: UsageTotals) => number): string {
  return usage ? formatCount(pick(usage)) : "-";
}

function columns(root: string): Column<Row>[] {
  return [
    {
      id: "name",
      header: "Endpoint",
      cell: ({ endpoint }) => (
        <span className="flex flex-wrap items-center gap-x-2 gap-y-1">
          <Link href={servingHref(root, endpoint.name, "gateway")} className="font-medium break-all text-ink hover:text-accent hover:underline" aria-label={`Gateway settings of ${endpoint.name}`}>
            {endpoint.name}
          </Link>
          <ServingStatePill state={endpoint.state} />
        </span>
      ),
      sortValue: ({ endpoint }) => endpoint.name,
      flags: ({ endpoint }) => [
        ...(endpoint.config.usage_tracking === false ? ["usage tracking off"] : []),
        ...(endpoint.config.payload_logging ? ["payload logging"] : []),
        ...(endpoint.config.inference_table?.enabled ? ["inference table"] : []),
      ],
    },
    {
      id: "settings",
      header: "Limits and guardrails",
      flex: true,
      cell: ({ endpoint }) => {
        const lines = gatewaySummary(endpoint.config);
        return lines.length === 0 ? (
          <span className="text-xs text-muted">None</span>
        ) : (
          <div className="flex flex-wrap gap-1">
            {lines.map((line) => (
              <Chip key={line}>{line}</Chip>
            ))}
          </div>
        );
      },
    },
    { id: "requests", header: "Requests 24 h", numeric: true, cell: ({ usage }) => count(usage, (u) => u.requests), sortValue: ({ usage }) => usage?.requests ?? -1 },
    { id: "tokens", header: "Tokens 24 h", numeric: true, cell: ({ usage }) => count(usage, (u) => u.tokens), sortValue: ({ usage }) => usage?.tokens ?? -1, hideBelow: "sm" },
    { id: "errors", header: "Errors 24 h", numeric: true, cell: ({ usage }) => count(usage, (u) => u.errors), sortValue: ({ usage }) => usage?.errors ?? -1, hideBelow: "md" },
    {
      id: "p95",
      header: "p95 24 h",
      numeric: true,
      headerHint: "Worst p95 latency of the day's buckets.",
      cell: ({ usage }) => (usage?.p95 == null ? "-" : formatDuration(usage.p95)),
      sortValue: ({ usage }) => usage?.p95 ?? -1,
      hideBelow: "lg",
    },
  ];
}

/** Totals over every endpoint the caller can see; p95 is the worst endpoint's. */
export function aggregateUsage(rows: Row[]): UsageTotals {
  return rows.reduce<UsageTotals>(
    (sum, { usage }) => ({
      requests: sum.requests + (usage?.requests ?? 0),
      tokens: sum.tokens + (usage?.tokens ?? 0),
      errors: sum.errors + (usage?.errors ?? 0),
      p95: usage?.p95 == null ? sum.p95 : Math.max(sum.p95 ?? 0, usage.p95),
    }),
    { requests: 0, tokens: 0, errors: 0, p95: null },
  );
}

/**
 * /w/<workspace>/ai-gateway: the AI gateway of this workspace's data plane
 * (ADR-026) - every endpoint's rate limits, fallback, logging and
 * guardrails with its last-24-hours usage, the provider connections (BYOK),
 * and how to call the OpenAI-compatible surface from an SDK. Aggregate
 * counts only: payloads and traces stay on each endpoint (Inference table,
 * Traces), behind SELECT on its tables. Settings are changed on each
 * endpoint's Rate limits & guardrails tab.
 */
export function GatewayPage() {
  const endpoints = useServingEndpoints();
  const connections = useProviderConnections();
  const { root } = useWorkspaceRoute();
  const [now] = useState(() => Date.now());
  const names = (endpoints.data ?? []).map((e) => e.name);
  const usage = useUsageSummaries(names, now);
  const rows: Row[] | undefined = endpoints.data?.map((endpoint, i) => {
    const buckets = usage[i]?.data as UsageBucket[] | undefined;
    return { endpoint, usage: buckets ? usageTotals(buckets) : null };
  });
  const totals = aggregateUsage(rows ?? []);
  const guarded = (endpoints.data ?? []).filter((e) => e.config.guardrails).length;
  const limited = (endpoints.data ?? []).filter((e) => (e.config.rate_limits?.length ?? 0) > 0).length;
  const loading = endpoints.isPending || usage.some((u) => u.isPending);

  return (
    <PageBody>
      <PageHeader
        title="AI gateway"
        icon={Network}
        description="One OpenAI-compatible gateway in this workspace's data plane. Every endpoint call passes through it with rate limits, guardrails and usage counts; provider keys never leave the data plane."
      />
      <section aria-label="Usage, last 24 hours" className="mb-4 grid grid-cols-2 gap-3 md:grid-cols-3 xl:grid-cols-5">
        <StatTile label="Endpoints" icon={Network} value={formatCount(endpoints.data?.length ?? 0)} hint={`${guarded} with guardrails, ${limited} with rate limits`} loading={endpoints.isPending} />
        <StatTile label="Requests 24 h" icon={Activity} value={formatCount(totals.requests)} loading={loading} />
        <StatTile label="Tokens 24 h" icon={Coins} value={formatCount(totals.tokens)} hint="input and output" loading={loading} />
        <StatTile
          label="Errors 24 h"
          icon={AlertTriangle}
          value={formatCount(totals.errors)}
          hint={totals.requests > 0 ? `${((totals.errors / totals.requests) * 100).toFixed(1)}% of requests` : undefined}
          alert={totals.errors > 0}
          loading={loading}
        />
        <StatTile label="p95 latency 24 h" icon={Timer} value={totals.p95 === null ? "-" : formatDuration(totals.p95)} hint="worst endpoint" loading={loading} />
      </section>
      <div className="flex flex-col gap-4">
        <Card title="Endpoints" description="Open one to change its rate limits and guardrails. Counts only: payloads and traces are never shown here." flush>
          <DataTable
            aria-label="Gateway settings by endpoint"
            columns={columns(root)}
            rows={rows}
            rowKey={(row) => row.endpoint.name}
            error={endpoints.error}
            onRetry={() => void endpoints.refetch()}
            defaultSort={{ id: "name", desc: false }}
            empty={<EmptyState kind="no-data" compact title="No endpoints" description="Create a serving endpoint; it is reachable through the gateway at once." />}
          />
        </Card>
        <Card title="Provider connections" description="OPENAI_COMPATIBLE catalog connections hold provider keys (bring your own key). Account admins create them under Account, Catalog; serving an external model needs USE CONNECTION.">
          {connections.error ? (
            <ErrorBanner error={connections.error} onRetry={() => void connections.refetch()} />
          ) : connections.isPending ? (
            <p className="text-xs text-muted">Loading...</p>
          ) : (connections.data ?? []).length === 0 ? (
            <p className="text-xs text-muted">No provider connections you can see.</p>
          ) : (
            <ul aria-label="Provider connections" className="flex flex-col divide-y divide-border">
              {(connections.data ?? []).map((c) => (
                <li key={c.name} className="flex flex-wrap items-center justify-between gap-2 py-1.5 text-[13px]">
                  <span className="font-medium text-ink">{c.name}</span>
                  <span className="font-mono text-xs break-all text-muted">{c.options?.base_url ?? "-"}</span>
                </li>
              ))}
            </ul>
          )}
        </Card>
        <SdkSnippet endpoint={endpoints.data?.[0]?.name} />
      </div>
    </PageBody>
  );
}

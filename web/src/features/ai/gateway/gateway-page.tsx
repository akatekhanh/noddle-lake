"use client";

import { Network } from "lucide-react";
import Link from "next/link";
import { useState } from "react";
import { Card, Chip, DataTable, EmptyState, ErrorBanner, PageBody, PageHeader, StatTile, type Column } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import type { ServingEndpoint, UsageBucket } from "@/lib/api/endpoints/ai";
import { formatCount } from "@/lib/format";
import { useProviderConnections, useServingEndpoints, useUsageSummaries } from "../queries";
import { gatewaySummary } from "../serving/gateway-form";
import { servingHref } from "../serving/serving-page";
import { usageTotals, type UsageTotals } from "../serving/usage-tab";
import { ServingStatePill } from "../shared/state";
import { SdkSnippet } from "./sdk-snippet";

type Row = { endpoint: ServingEndpoint; usage: UsageTotals | null };

function columns(root: string): Column<Row>[] {
  return [
    {
      id: "name",
      header: "Endpoint",
      cell: ({ endpoint }) => (
        <Link href={servingHref(root, endpoint.name, "gateway")} className="font-medium break-all text-ink hover:text-accent hover:underline" aria-label={`Gateway settings of ${endpoint.name}`}>
          {endpoint.name}
        </Link>
      ),
      sortValue: ({ endpoint }) => endpoint.name,
      flags: ({ endpoint }) => [
        ...(endpoint.config.usage_tracking === false ? ["usage tracking off"] : []),
        ...(endpoint.config.payload_logging ? ["payload logging"] : []),
      ],
    },
    { id: "state", header: "State", cell: ({ endpoint }) => <ServingStatePill state={endpoint.state} />, hideBelow: "sm" },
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
    {
      id: "requests",
      header: "Requests 24 h",
      numeric: true,
      cell: ({ usage }) => (usage ? formatCount(usage.requests) : "-"),
      sortValue: ({ usage }) => usage?.requests ?? -1,
    },
    {
      id: "errors",
      header: "Errors 24 h",
      numeric: true,
      cell: ({ usage }) => (usage ? formatCount(usage.errors) : "-"),
      sortValue: ({ usage }) => usage?.errors ?? -1,
      hideBelow: "md",
    },
  ];
}

/**
 * /w/<workspace>/ai-gateway: the AI gateway of this workspace's data plane
 * (ADR-026) - every endpoint's rate limits, logging and guardrails with its
 * last-24-hours usage, the provider connections (BYOK), and how to call the
 * OpenAI-compatible surface from an SDK. Settings are changed on each
 * endpoint's Gateway tab.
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
  const totals = (rows ?? []).reduce(
    (sum, row) => ({ requests: sum.requests + (row.usage?.requests ?? 0), tokens: sum.tokens + (row.usage?.tokens ?? 0), errors: sum.errors + (row.usage?.errors ?? 0) }),
    { requests: 0, tokens: 0, errors: 0 },
  );
  const guarded = (endpoints.data ?? []).filter((e) => e.config.guardrails).length;
  const loading = endpoints.isPending || usage.some((u) => u.isPending);

  return (
    <PageBody>
      <PageHeader
        title="AI gateway"
        icon={Network}
        description="One OpenAI-compatible gateway in this workspace's data plane. Every endpoint call passes through it with rate limits, guardrails and usage counts; provider keys never leave the data plane."
      />
      <div className="mb-4 grid grid-cols-2 gap-3 lg:grid-cols-4">
        <StatTile label="Endpoints" value={formatCount(endpoints.data?.length ?? 0)} hint={`${guarded} with guardrails`} loading={endpoints.isPending} />
        <StatTile label="Requests 24 h" value={formatCount(totals.requests)} loading={loading} />
        <StatTile label="Tokens 24 h" value={formatCount(totals.tokens)} loading={loading} />
        <StatTile label="Errors 24 h" value={formatCount(totals.errors)} loading={loading} />
      </div>
      <div className="flex flex-col gap-4">
        <Card title="Endpoints" description="Open one to change its gateway settings. Counts only; payloads are never part of usage." flush>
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

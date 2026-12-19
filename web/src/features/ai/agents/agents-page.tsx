"use client";

import { Bot, MessageSquareText } from "lucide-react";
import Link from "next/link";
import { Card, DataTable, EmptyState, ErrorBanner, PageBody, PageHeader, type Column } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { useUrlState } from "@/lib/url-state";
import { LevelChip, ServingStatePill } from "../shared/state";
import { reaches } from "../serving/model";
import { servingHref } from "../serving/serving-page";
import { AgentChat } from "./agent-chat";
import { AgentDefinition } from "./agent-definition";
import type { AgentEndpoint } from "./agent-endpoints";
import { useAgentEndpoints } from "./queries";

/** "main.ai.support v3" for each agent entity of an endpoint. */
function agentLabel(row: AgentEndpoint): string {
  return row.entities.map((e) => `${e.model} v${e.version.version}`).join(", ");
}

/**
 * /w/<workspace>/agents: serving endpoints that serve an agent version, and
 * a test chat with the picked one (?endpoint=) that streams each model turn
 * and tool call as it happens, as the signed-in user. The definition is
 * edited as a new model version on the Models page.
 */
export function AgentsPage() {
  const { root } = useWorkspaceRoute();
  const agents = useAgentEndpoints();
  const { get, patch } = useUrlState();
  const picked = agents.data?.find((a) => a.endpoint.name === get("endpoint")) ?? agents.data?.[0];

  const columns: Column<AgentEndpoint>[] = [
    {
      id: "name",
      header: "Endpoint",
      cell: (row) => (
        <Link href={servingHref(root, row.endpoint.name)} className="font-medium break-all text-ink hover:text-accent hover:underline" onClick={(e) => e.stopPropagation()}>
          {row.endpoint.name}
        </Link>
      ),
      sortValue: (row) => row.endpoint.name,
    },
    {
      id: "agent",
      header: "Agent version",
      flex: true,
      cell: (row) => (
        <span className="flex flex-col">
          <span className="font-mono text-xs break-all">{agentLabel(row)}</span>
          <span className="text-xs text-muted">
            {row.entities[0]?.agent ? `Thinks with ${row.entities[0].agent.chat_endpoint}, ${(row.entities[0].agent.tools ?? []).length} tools` : null}
          </span>
        </span>
      ),
    },
    { id: "state", header: "State", cell: (row) => <ServingStatePill state={row.endpoint.state} /> },
    { id: "level", header: "Your access", cell: (row) => <LevelChip level={row.endpoint.caller_level} />, hideBelow: "sm" },
  ];

  return (
    <PageBody>
      <PageHeader
        title="Agents"
        icon={Bot}
        description="Endpoints that serve an agent: a model version with a system prompt, a chat endpoint, tools and a step limit, run by the AI gateway as each caller. Register agent versions on the Models page."
      />
      {agents.error ? <ErrorBanner error={agents.error} onRetry={agents.refetch} /> : null}
      <Card flush title="Agent endpoints" count={agents.data?.length}>
        <DataTable
          aria-label="Agent endpoints"
          urlPrefix="ag_"
          columns={columns}
          rows={agents.isPending ? undefined : (agents.data ?? [])}
          rowKey={(row) => row.endpoint.name}
          activeKey={picked?.endpoint.name ?? null}
          onRowClick={(row) => patch({ endpoint: row.endpoint.name }, "replace")}
          empty={
            <EmptyState
              kind="no-data"
              title="No agent endpoints"
              description="Register an agent version of a model on the Models page, then serve it from Model serving. Endpoints you may not view are not listed."
              action={<Link href={`${root}/models`} className="text-xs font-medium text-accent hover:underline">Open Models</Link>}
            />
          }
        />
      </Card>
      {picked ? (
        <div className="grid gap-4 lg:grid-cols-[minmax(0,1fr)_20rem]">
          <Card title={`Test ${picked.endpoint.name}`} icon={MessageSquareText} description="Runs go through the AI gateway as you, with your rights on every tool; each run is one trace of the endpoint. The conversation stays in this tab.">
            <AgentChat key={picked.endpoint.name} endpoint={picked.endpoint.name} canQuery={reaches(picked.endpoint.caller_level, "CAN_QUERY")} />
          </Card>
          <Card title="Definition" description={agentLabel(picked)}>
            {picked.entities[0]?.agent ? <AgentDefinition agent={picked.entities[0].agent} /> : <p className="text-xs text-muted">The definition is not readable.</p>}
          </Card>
        </div>
      ) : null}
    </PageBody>
  );
}

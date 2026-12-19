"use client";

import { ClipboardCheck } from "lucide-react";
import Link from "next/link";
import { Card, EmptyState, ErrorBanner, PageBody, PageHeader, Select, Skeleton, TabPanel, Tabs } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { useDetailTab } from "@/features/catalog/shared/use-detail-tab";
import { useUrlState } from "@/lib/url-state";
import { useAgentEndpoints } from "../agents/queries";
import { reaches } from "../serving/model";
import { LevelChip } from "../shared/state";
import { ChatTab } from "./chat-tab";
import { QueueTab } from "./queue-tab";

const TABS = ["queue", "chat"] as const;

/**
 * /w/<workspace>/review (?endpoint=, ?tab=): the review app for subject-
 * matter experts. Pick an agent endpoint; the Queue lists its runs to label
 * (thumbs, rationale, expected answer, optionally added to a dataset) and
 * the Chat tab talks to the agent with answers that can be labeled the
 * same way. Labels are kept next to the endpoint's traces in the data plane.
 */
export function ReviewPage() {
  const { root } = useWorkspaceRoute();
  const agents = useAgentEndpoints();
  const { get, patch } = useUrlState();
  const [tab, setTab] = useDetailTab(TABS, "queue");
  const picked = agents.data?.find((a) => a.endpoint.name === get("endpoint")) ?? agents.data?.[0];
  const endpoint = picked?.endpoint;
  const canQuery = reaches(endpoint?.caller_level, "CAN_QUERY");

  return (
    <PageBody>
      <PageHeader
        title="Review app"
        icon={ClipboardCheck}
        description="Label an agent's answers: rate its runs, say why, and give the answer it should have given. Labels can grow an evaluation dataset."
        actions={
          agents.data && agents.data.length > 0 ? (
            <div className="flex items-center gap-2">
              <Select
                size="sm"
                aria-label="Agent endpoint"
                className="w-56"
                value={endpoint?.name ?? ""}
                onValueChange={(value) => patch({ endpoint: value, drawer: null }, "replace")}
                options={agents.data.map((a) => ({ value: a.endpoint.name, label: a.endpoint.name }))}
              />
              <LevelChip level={endpoint?.caller_level} />
            </div>
          ) : null
        }
      />
      {agents.error ? <ErrorBanner error={agents.error} onRetry={agents.refetch} /> : null}
      {agents.isPending ? (
        <Skeleton className="h-40 w-full" />
      ) : !endpoint ? (
        <Card>
          <EmptyState
            kind="no-data"
            title="No agent endpoint to review"
            description="The review app works on serving endpoints that serve an agent version and that you may view."
            action={
              <Link href={`${root}/agents`} className="text-xs font-medium text-accent hover:underline">
                Open Agents
              </Link>
            }
          />
        </Card>
      ) : (
        <Tabs
          aria-label="Review sections"
          value={tab}
          onValueChange={setTab}
          items={[
            { value: "queue", label: "Queue" },
            { value: "chat", label: "Chat" },
          ]}
        >
          <TabPanel value="queue">
            <QueueTab key={endpoint.name} endpoint={endpoint} canQuery={canQuery} />
          </TabPanel>
          <TabPanel value="chat">
            <ChatTab key={endpoint.name} endpoint={endpoint} canQuery={canQuery} />
          </TabPanel>
        </Tabs>
      )}
    </PageBody>
  );
}

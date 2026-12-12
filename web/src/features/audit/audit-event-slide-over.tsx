"use client";

import type { ReactNode } from "react";
import { Card, Chip, SlideOver } from "@/components/kit";
import type { AuditEvent } from "@/lib/api/types";
import { OutcomeCell } from "./audit-table";
import { formatEventTime, formatParams, principalLabel } from "./format";

type Props = {
  event: AuditEvent | null;
  onClose: () => void;
  workspaceName?: (id: string) => string;
};

type Fact = { label: string; value: ReactNode; mono?: boolean };

/** Every field of one audit event, request parameters as formatted JSON. */
export function AuditEventSlideOver({ event, onClose, workspaceName }: Props) {
  return (
    <SlideOver
      open={event !== null}
      onOpenChange={(open) => (open ? undefined : onClose())}
      title={event ? event.action : "Audit event"}
      subtitle={event ? formatEventTime(event.event_time) : undefined}
      expandable
    >
      {event ? <EventBody event={event} workspaceName={workspaceName} /> : null}
    </SlideOver>
  );
}

function EventBody({ event, workspaceName }: { event: AuditEvent; workspaceName?: (id: string) => string }) {
  const params = formatParams(event.request_params);
  const workspace = event.workspace_id ? (workspaceName ? `${workspaceName(event.workspace_id)} (${event.workspace_id})` : event.workspace_id) : null;
  const facts: Fact[] = [
    { label: "Outcome", value: <OutcomeCell event={event} /> },
    {
      label: "Principal",
      value: (
        <span className="flex flex-wrap items-center gap-1.5">
          {principalLabel(event)}
          {event.internal ? <Chip>internal</Chip> : <Chip tone="outline">external</Chip>}
        </span>
      ),
    },
    { label: "Job", value: event.job_id, mono: true },
    { label: "Workspace", value: workspace },
    { label: "Service", value: event.service },
    { label: "Action", value: event.action, mono: true },
    { label: "Request", value: `${event.method} ${event.path}`, mono: true },
    { label: "Status code", value: String(event.status_code) },
    { label: "Error code", value: event.error_code, mono: true },
    { label: "Source address", value: event.source_address, mono: true },
    { label: "User agent", value: event.user_agent, mono: true },
    { label: "Time", value: `${formatEventTime(event.event_time)} (${event.event_time})` },
    { label: "Event id", value: event.event_id, mono: true },
  ];
  return (
    <div className="flex flex-col gap-4">
      <Card title="Event">
        <dl className="grid grid-cols-1 gap-x-6 gap-y-2.5 sm:grid-cols-[max-content_1fr]">
          {facts.map((fact) => (
            <div key={fact.label} className="contents">
              <dt className="text-xs text-muted">{fact.label}</dt>
              <dd className={fact.mono ? "font-mono text-xs break-all text-foreground" : "text-[13px] break-words text-foreground"}>
                {fact.value ?? "-"}
              </dd>
            </div>
          ))}
        </dl>
      </Card>
      <Card title="Request parameters" description="Kept only for governance changes; never tokens, SQL or credentials.">
        {params ? (
          <pre aria-label="Request parameters" className="overflow-x-auto rounded-md bg-subtle px-3 py-2 font-mono text-xs whitespace-pre-wrap break-all text-ink">
            {params}
          </pre>
        ) : (
          <p className="text-xs text-muted">This action keeps no request parameters.</p>
        )}
      </Card>
    </div>
  );
}

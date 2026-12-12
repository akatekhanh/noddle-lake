import type { ReactNode } from "react";
import { formatTimestamp } from "@/lib/format";
import { instanceCapacity } from "@/lib/api/endpoints/oltp";
import type { DatabaseInstance } from "@/lib/api/types";
import { InstanceState } from "./instance-state";

/** Compact facts at the top of the instance slide-over. */
export function InstanceFacts({ instance }: { instance: DatabaseInstance }) {
  const facts: [string, ReactNode, boolean?][] = [
    ["State", <InstanceState key="state" instance={instance} />],
    ["Owner", instance.owner],
    ["Database", instance.database, true],
    ...(instanceCapacity(instance) ? ([["Capacity", instanceCapacity(instance), true]] as [string, ReactNode, boolean][]) : []),
    ["Created", formatTimestamp(instance.created_at)],
  ];
  return (
    <dl className="mb-4 grid grid-cols-1 gap-x-6 gap-y-2 rounded-lg border border-border px-4 py-3 sm:grid-cols-[max-content_1fr]">
      {facts.map(([label, value, mono]) => (
        <div key={label} className="contents">
          <dt className="text-xs text-muted">{label}</dt>
          <dd className={mono ? "font-mono text-xs break-all text-foreground" : "text-[13px] text-foreground"}>{value}</dd>
        </div>
      ))}
      <p className="text-xs text-muted sm:col-span-2">Connection details stay in the data plane. Connect issues a short-lived login straight from it; the console stores none.</p>
    </dl>
  );
}

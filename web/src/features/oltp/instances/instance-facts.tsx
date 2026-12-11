import type { ReactNode } from "react";
import { formatTimestamp } from "@/lib/format";
import type { DatabaseInstance } from "@/lib/api/types";
import { InstanceState } from "./instance-state";

/** Compact facts at the top of the instance slide-over. */
export function InstanceFacts({ instance }: { instance: DatabaseInstance }) {
  const facts: [string, ReactNode, boolean?][] = [
    ["State", <InstanceState key="state" instance={instance} />],
    ["Owner", instance.owner],
    ["Database", instance.database, true],
    ["Created", formatTimestamp(instance.created_at)],
  ];
  return (
    <dl className="mb-4 grid grid-cols-1 gap-x-6 gap-y-2 rounded-lg border border-parchment px-4 py-3 sm:grid-cols-[max-content_1fr]">
      {facts.map(([label, value, mono]) => (
        <div key={label} className="contents">
          <dt className="text-xs text-muted">{label}</dt>
          <dd className={mono ? "font-mono text-xs break-all text-foreground" : "text-[13px] text-foreground"}>{value}</dd>
        </div>
      ))}
      <p className="text-xs text-muted sm:col-span-2">Connection details stay in the data plane; the console never sees a Postgres password.</p>
    </dl>
  );
}

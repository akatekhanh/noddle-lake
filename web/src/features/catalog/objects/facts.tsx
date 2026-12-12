import type { ReactNode } from "react";
import { Card } from "@/components/kit";
import { formatTimestamp } from "@/lib/format";

export type Fact = { label: string; value: ReactNode; mono?: boolean };

/** Key-value facts of a schema object (no properties card: these objects carry none). */
export function FactsCard({ title = "About", facts }: { title?: string; facts: Fact[] }) {
  return (
    <Card title={title}>
      <dl className="grid grid-cols-1 gap-x-6 gap-y-2.5 sm:grid-cols-[max-content_1fr]">
        {facts.map((fact) => (
          <div key={fact.label} className="contents">
            <dt className="text-xs text-muted">{fact.label}</dt>
            <dd className={fact.mono ? "font-mono text-xs break-all text-foreground" : "text-[13px] break-words text-foreground"}>{fact.value ?? "-"}</dd>
          </div>
        ))}
      </dl>
    </Card>
  );
}

type Audit = { created_at?: number; created_by?: string; updated_at?: number | null };

/** Created / updated facts shared by every UC object. */
export function auditFacts(data: Audit): Fact[] {
  return [
    { label: "Created", value: data.created_at ? `${formatTimestamp(data.created_at)} by ${data.created_by ?? "-"}` : "-" },
    { label: "Updated", value: data.updated_at ? formatTimestamp(data.updated_at) : "-" },
  ];
}

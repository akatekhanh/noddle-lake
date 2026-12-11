import type { ReactNode } from "react";
import { Card } from "@/components/kit";

export type DetailItem = { label: string; value: ReactNode; mono?: boolean };

/** Key-value facts of a securable, plus its properties. */
export function DetailsList({ items, properties }: { items: DetailItem[]; properties?: Record<string, string> }) {
  const entries = Object.entries(properties ?? {});
  return (
    <div className="flex flex-col gap-4">
      <Card title="About">
        <dl className="grid grid-cols-1 gap-x-6 gap-y-2.5 sm:grid-cols-[max-content_1fr]">
          {items.map((item) => (
            <div key={item.label} className="contents">
              <dt className="text-xs text-muted">{item.label}</dt>
              <dd className={item.mono ? "font-mono text-xs break-all text-foreground" : "text-[13px] break-words text-foreground"}>
                {item.value ?? "-"}
              </dd>
            </div>
          ))}
        </dl>
      </Card>
      <Card title="Properties">
        {entries.length === 0 ? (
          <p className="text-xs text-muted">No properties.</p>
        ) : (
          <dl className="grid grid-cols-1 gap-x-6 gap-y-1.5 font-mono text-xs sm:grid-cols-[max-content_1fr]">
            {entries.map(([key, value]) => (
              <div key={key} className="contents">
                <dt className="text-muted">{key}</dt>
                <dd className="break-all text-foreground">{value}</dd>
              </div>
            ))}
          </dl>
        )}
      </Card>
    </div>
  );
}

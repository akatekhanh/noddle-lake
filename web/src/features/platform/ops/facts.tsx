import type { ReactNode } from "react";

/** Label / value pairs, stacked on phones, two columns from sm up. */
export function Facts({ items }: { items: { label: string; value: ReactNode; mono?: boolean }[] }) {
  return (
    <dl className="grid grid-cols-1 gap-x-6 gap-y-2.5 sm:grid-cols-[max-content_1fr]">
      {items.map((item) => (
        <div key={item.label} className="contents">
          <dt className="text-xs text-muted">{item.label}</dt>
          <dd className={item.mono ? "font-mono text-xs break-all text-foreground" : "text-[13px] break-words text-foreground"}>{item.value ?? "-"}</dd>
        </div>
      ))}
    </dl>
  );
}

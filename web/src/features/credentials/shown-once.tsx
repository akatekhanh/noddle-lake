"use client";

import { AlertTriangle } from "lucide-react";
import { CopyValue } from "@/features/compute/detail/copy-block";

type Props = {
  /** What to do with it, e.g. "Store it in your automation's secret store." */
  instruction: string;
  values: { label: string; value: string }[];
};

/**
 * A credential the server returns once (service-principal secrets, personal
 * access tokens). The console keeps no copy: it lives in the mutation result
 * only and is gone when the dialog closes.
 */
export function ShownOnce({ instruction, values }: Props) {
  return (
    <div className="flex flex-col gap-3 text-[13px]">
      <div role="note" className="flex items-start gap-2 rounded-md border border-ink px-3 py-2 text-xs text-foreground">
        <AlertTriangle aria-hidden className="mt-0.5 size-4 shrink-0 text-ink" />
        <p>
          <span className="font-semibold text-ink">Shown once.</span> Copy it now; it cannot be shown again. {instruction}
        </p>
      </div>
      <dl className="grid grid-cols-[max-content_1fr] items-center gap-x-4 gap-y-1.5">
        {values.map((v) => (
          <CopyValue key={v.label} label={v.label} value={v.value} />
        ))}
      </dl>
    </div>
  );
}

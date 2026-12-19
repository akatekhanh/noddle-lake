"use client";

import { CopyButton } from "@/components/kit";
import { Hint } from "./hint";

export { CopyButton };

/** An id in monospace (shortened when `short`), the full value in a tooltip, plus a copy button. */
export function CopyId({ value, short, label = "Copy id" }: { value: string; short?: number; label?: string }) {
  const shown = short && value.length > short ? value.slice(0, short) : value;
  return (
    <span className="inline-flex min-w-0 items-center gap-0.5">
      <Hint label={shown === value ? null : value} mono>
        <span className="ident truncate text-muted">{shown}</span>
      </Hint>
      <CopyButton value={value} label={label} />
    </span>
  );
}

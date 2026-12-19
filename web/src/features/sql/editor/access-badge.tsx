"use client";

import { Hint } from "@/components/patterns";
import { cn } from "@/components/kit";
import type { AccessSummary } from "./codemirror/access-lint";

/**
 * Next to Run: how many access cues the editor shows (tables not found, or
 * without SELECT / MODIFY), with their sentences on hover. Run is never
 * blocked - the server decides, and a cue may be stale - so this only warns.
 */
export function AccessBadge({ summary }: { summary: AccessSummary }) {
  // Distinct sentences: a table named twice counts once.
  const count = summary.messages.length;
  if (count === 0) return null;
  const noun = count === 1 ? "table" : "tables";
  return (
    <Hint
      label={
        <span className="flex max-w-xs flex-col gap-1">
          {summary.messages.map((m) => (
            <span key={m}>{m}</span>
          ))}
          <span className="text-surface/70">Run still sends the statement; the server checks every table.</span>
        </span>
      }
    >
      <span
        tabIndex={0}
        data-access-badge
        className="inline-flex h-[30px] items-center gap-1.5 rounded-md border border-border bg-surface px-2 text-xs text-ink tabular-nums focus-visible:outline-2"
      >
        <span aria-hidden className={cn("size-1.5 rounded-full", summary.errors > 0 ? "bg-destructive" : "bg-ember")} />
        {count} {noun} without access
      </span>
    </Hint>
  );
}

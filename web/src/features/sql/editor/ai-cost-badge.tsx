"use client";

import { Hint } from "@/components/patterns";

const BADGE = "inline-flex h-[30px] items-center gap-1.5 rounded-md border border-border bg-surface px-2 text-xs text-ink focus-visible:outline-2";

/** A SQL warehouse statement stops past this many AI rows by default (business-spec ai.ai_functions). */
export const WAREHOUSE_AI_ROW_GUARD = 1000;

/**
 * Next to Run, beside the access badge: the statement Run would send calls
 * AI functions (or vector_search). Each row is a model call billed by the
 * endpoint's provider, so the hint explains the row guard and where LIMIT
 * has to go. Only a cue - Run is never blocked.
 */
export function AiCostBadge({ functions, marts = false }: { functions: string[]; marts?: boolean }) {
  if (functions.length === 0) return null;
  if (marts) {
    // The serving engine answers marts only; AI functions run on SQL warehouses and in jobs.
    return (
      <Hint label={<span className="flex max-w-xs flex-col gap-1">{`${functions.join(", ")} run on a SQL warehouse or in a job, not over served marts. Pick a SQL warehouse above.`}</span>}>
        <span tabIndex={0} data-ai-cost-badge className={BADGE}>
          <span aria-hidden className="size-1.5 rounded-full bg-ember" />
          AI functions need a SQL warehouse
        </span>
      </Hint>
    );
  }
  const rowCalls = functions.filter((f) => f !== "vector_search");
  const label = rowCalls.length > 0 ? "Calls AI functions" : "Calls vector search";
  return (
    <Hint
      label={
        <span className="flex max-w-xs flex-col gap-1">
          <span className="font-mono">{functions.join(", ")}</span>
          {rowCalls.length > 0 ? (
            <>
              <span>Each row is a model call billed by the endpoint&apos;s provider; identical inputs in a batch are sent once.</span>
              <span>
                A SQL warehouse statement stops past {WAREHOUSE_AI_ROW_GUARD.toLocaleString("en-US")} AI rows. Put LIMIT in a subquery - functions run
                before an outer LIMIT:
              </span>
              <span className="font-mono">SELECT ai_gen(x) FROM (SELECT x FROM t LIMIT 10)</span>
              <span className="text-surface/70">Each call needs CAN_QUERY on the endpoint it uses.</span>
            </>
          ) : (
            <span>One query to the index through the AI gateway, as you; rows come back only with SELECT on the index.</span>
          )}
        </span>
      }
    >
      <span tabIndex={0} data-ai-cost-badge className={BADGE}>
        <span aria-hidden className="size-1.5 rounded-full bg-accent" />
        {label}
      </span>
    </Hint>
  );
}

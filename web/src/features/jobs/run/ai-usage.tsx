import { Card, StatTile } from "@/components/kit";
import { formatCount, formatPercent } from "@/lib/format";
import type { Job } from "@/lib/api/types";
import { isActive } from "../job-format";

type Usage = NonNullable<Job["ai_usage"]>;

/** Whether the run called AI functions (it has counts). */
export function hasAiUsage(job: Pick<Job, "ai_usage">): job is { ai_usage: Usage } {
  return job.ai_usage != null;
}

/**
 * AI function counts of a sql run (batch inference, Job.ai_usage): rows sent,
 * rows that ended with an error, gateway calls and tokens. Counts only; the
 * prompts and answers stay in the data plane. Live while the run is active.
 */
export function AiUsageCard({ job }: { job: Job }) {
  if (!hasAiUsage(job)) return null;
  const { rows, failed_rows: failed, calls, tokens } = job.ai_usage;
  const live = isActive(job);
  const description = live
    ? "AI function counts so far; they update while the run is active."
    : "AI function counts of the last attempt. Row errors are in the target table when ai_query ran with fail_on_error false.";
  return (
    <Card title="AI functions" description={description}>
      {/* Sized by the card, not the viewport: the run slide-over is narrow, so four tiles would cut their hints. */}
      <div className="@container">
        <div className="grid grid-cols-2 gap-2 @xl:grid-cols-4">
          <StatTile label="Rows" value={formatCount(rows)} hint={live ? "sent so far" : "sent"} />
          <StatTile label="Row errors" value={formatCount(failed)} alert={failed > 0} hint={rows > 0 ? `${formatPercent(failed, rows)} of rows` : undefined} />
          <StatTile label="Calls" value={formatCount(calls)} hint="incl. retries" />
          <StatTile label="Tokens" value={formatCount(tokens)} hint={tokens === 0 && calls > 0 ? "not reported by the provider" : undefined} />
        </div>
      </div>
    </Card>
  );
}

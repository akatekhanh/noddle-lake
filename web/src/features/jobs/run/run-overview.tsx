import { AlertTriangle } from "lucide-react";
import { Card } from "@/components/kit";
import type { Job } from "@/lib/api/types";
import { AiUsageCard } from "./ai-usage";
import { RunFacts } from "./run-facts";
import { StateTimeline } from "./state-timeline";

type Props = { job: Job; me: string; now: number };

/** Overview tab: timeline, facts, the SQL (payload.sql of a sql job), AI function counts, result summary and error. */
export function RunOverview({ job, me, now }: Props) {
  const { sql, catalog } = job.payload;
  return (
    <div className="flex flex-col gap-4">
      {job.error ? (
        <div role="alert" className="flex items-start gap-2 rounded-md border border-destructive/40 bg-destructive/5 px-3 py-2">
          <AlertTriangle aria-hidden className="mt-0.5 size-4 shrink-0 text-destructive" />
          <div className="min-w-0 text-xs">
            <p className="font-semibold text-ink">Error</p>
            <p className="font-mono break-words whitespace-pre-wrap text-foreground">{job.error}</p>
          </div>
        </div>
      ) : null}
      <Card title="State">
        <StateTimeline job={job} />
      </Card>
      <Card title="Details">
        <RunFacts job={job} me={me} now={now} />
      </Card>
      {sql ? (
        <Card title="SQL" description={catalog ? `In catalog ${catalog} (attached as lake).` : undefined}>
          <pre className="overflow-x-auto font-mono text-xs leading-5 whitespace-pre-wrap text-foreground">{sql}</pre>
        </Card>
      ) : null}
      <AiUsageCard job={job} />
      <Card title="Result summary" description="What the agent reported on completion; never table data.">
        {job.result ? (
          <pre className="overflow-x-auto font-mono text-xs leading-5 text-foreground">{JSON.stringify(job.result, null, 2)}</pre>
        ) : (
          <p className="text-xs text-muted">{job.status === "succeeded" ? "The agent reported no summary." : "Reported when the run succeeds."}</p>
        )}
      </Card>
    </div>
  );
}

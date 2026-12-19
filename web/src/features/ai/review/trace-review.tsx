"use client";

import { ClipboardCheck, ThumbsDown, ThumbsUp } from "lucide-react";
import { useState } from "react";
import { Chip, cn, ErrorBanner, SkeletonRows, SlideOver, TabPanel, Tabs } from "@/components/kit";
import type { TraceAssessment } from "@/lib/api/endpoints/ai-agents";
import { formatTimestamp } from "@/lib/format";
import { agentExchange, traceSteps } from "../agents/agent-trace";
import { useTrace } from "../serving/trace-queries";
import { TraceBody } from "../serving/trace-waterfall";
import { formatSpanDuration } from "../serving/waterfall";
import { labelsOf } from "./label";
import { LabelForm } from "./label-form";

type Props = {
  endpoint: string;
  traceId: string | null;
  canQuery: boolean;
  assessments: readonly TraceAssessment[] | undefined;
  onClose: () => void;
};

/** One trace to review, in a right-side slide-over: question, answer, steps or spans, earlier labels and the label form. */
export function TraceReview({ endpoint, traceId, canQuery, assessments, onClose }: Props) {
  return (
    <SlideOver
      open={traceId !== null}
      onOpenChange={(open) => (open ? null : onClose())}
      title="Review answer"
      subtitle={traceId ? <span className="font-mono text-xs break-all">{traceId}</span> : null}
      icon={ClipboardCheck}
      width="xl"
      expandable
    >
      {traceId ? <Body key={traceId} endpoint={endpoint} traceId={traceId} canQuery={canQuery} labels={labelsOf(assessments, traceId)} /> : null}
    </SlideOver>
  );
}

function Body({ endpoint, traceId, canQuery, labels }: { endpoint: string; traceId: string; canQuery: boolean; labels: TraceAssessment[] }) {
  const trace = useTrace(endpoint, traceId);
  const [view, setView] = useState("steps");
  if (trace.error) return <ErrorBanner error={trace.error} onRetry={() => void trace.refetch()} />;
  if (!trace.data) return <SkeletonRows rows={6} />;
  const exchange = agentExchange(trace.data.spans);
  const steps = traceSteps(trace.data.spans);

  return (
    <div className="flex flex-col gap-4">
      <section aria-label="Question" className="flex flex-col gap-1">
        <h3 className="text-xs font-semibold text-ink">Question</h3>
        {exchange.request ? <p className="rounded-lg bg-ink px-3 py-2 text-[13px] whitespace-pre-wrap text-surface">{exchange.request}</p> : <p className="text-xs text-muted">Not recorded: this trace has no respond span (not an agent run, or still arriving).</p>}
      </section>
      <section aria-label="Answer" className="flex flex-col gap-1">
        <h3 className="text-xs font-semibold text-ink">Answer</h3>
        {exchange.response ? (
          <p className="rounded-lg border border-border bg-subtle px-3 py-2 text-[13px] whitespace-pre-wrap text-foreground">{exchange.response}</p>
        ) : (
          <p className="text-xs text-muted">No answer recorded.</p>
        )}
        {exchange.finishReason === "max_steps" ? <p className="text-xs text-muted">The run stopped at the agent&apos;s step limit.</p> : null}
      </section>
      <Tabs
        aria-label="Run detail"
        size="sm"
        value={view}
        onValueChange={setView}
        items={[
          { value: "steps", label: "Steps", count: steps.length },
          { value: "spans", label: "Spans" },
        ]}
      >
        <TabPanel value="steps">
          {steps.length === 0 ? (
            <p className="text-xs text-muted">No model turns or tool calls recorded.</p>
          ) : (
            <ol aria-label="Trace steps" className="flex flex-col divide-y divide-border rounded-md border border-border">
              {steps.map((s) => (
                <li key={s.span.span_id} className="flex flex-wrap items-center gap-2 px-2.5 py-1.5 text-xs">
                  <Chip size="sm" tone="outline">
                    {s.type === "tool" ? "Tool call" : "Model turn"}
                  </Chip>
                  <span className={cn("font-medium break-all", s.error ? "text-destructive" : "text-ink")}>{s.name}</span>
                  {s.error ? <span className="text-destructive">error</span> : null}
                  <span className="ml-auto text-muted tabular-nums">{formatSpanDuration(s.durationMs)}</span>
                </li>
              ))}
            </ol>
          )}
        </TabPanel>
        <TabPanel value="spans">
          <TraceBody endpoint={endpoint} traceId={traceId} />
        </TabPanel>
      </Tabs>
      {labels.length > 0 ? (
        <section aria-label="Earlier labels" className="flex flex-col gap-1.5">
          <h3 className="text-xs font-semibold text-ink">Earlier labels</h3>
          <ul className="flex flex-col gap-1.5">
            {labels.map((l) => (
              <li key={l.assessment_id} className="flex flex-col gap-0.5 rounded-md border border-border px-2.5 py-1.5 text-xs">
                <span className="flex items-center gap-1.5">
                  {l.rating === "up" ? <ThumbsUp aria-label="Good" className="size-3.5 text-ink" /> : <ThumbsDown aria-label="Bad" className="size-3.5 text-destructive" />}
                  <span className="font-medium text-ink">{l.labeler}</span>
                  <span className="text-muted">{formatTimestamp(l.at)}</span>
                </span>
                {l.rationale ? <span className="text-foreground">{l.rationale}</span> : null}
                {l.expected_response ? <span className="text-muted">Expected: {l.expected_response}</span> : null}
              </li>
            ))}
          </ul>
        </section>
      ) : null}
      <section aria-label="Your label" className="flex flex-col gap-1.5 rounded-md border border-border p-3">
        <h3 className="text-xs font-semibold text-ink">Your label</h3>
        <LabelForm endpoint={endpoint} traceId={traceId} exchange={exchange} canQuery={canQuery} />
      </section>
    </div>
  );
}

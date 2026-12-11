import { CircleDashed } from "lucide-react";
import { cn, normalizeStatus, STATUS } from "@/components/kit";
import { formatTimestamp } from "@/lib/format";
import type { Job } from "@/lib/api/types";
import { jobTimeline } from "../timeline";

/** The run's path through the job state machine, newest step last. */
export function StateTimeline({ job }: { job: Job }) {
  const steps = jobTimeline(job);
  return (
    <ol aria-label="State timeline" className="flex flex-col">
      {steps.map((step, index) => {
        const style = step.state === "end" ? null : STATUS[normalizeStatus(step.state)];
        const Icon = style?.icon ?? CircleDashed;
        const upcoming = step.status === "upcoming";
        return (
          <li key={`${step.state}-${index}`} aria-current={step.status === "current" ? "step" : undefined} className="relative flex gap-3 pb-3 last:pb-0">
            {index < steps.length - 1 ? <span aria-hidden className="absolute top-5 bottom-0 left-[9px] w-px bg-parchment" /> : null}
            <span className="relative flex size-5 shrink-0 items-center justify-center rounded-full bg-background">
              <Icon aria-hidden className={cn("size-4", upcoming ? "text-ink/40" : style?.iconClass, upcoming && "animate-none")} />
            </span>
            <div className={cn("min-w-0 text-xs", upcoming && "text-muted")}>
              <div className="flex flex-wrap items-baseline gap-x-2">
                <span className={cn("text-[13px] font-medium", upcoming ? "text-muted" : "text-ink")}>{style?.label ?? "Finished"}</span>
                {step.at ? <span className="text-muted tabular-nums">{formatTimestamp(step.at)}</span> : null}
              </div>
              {step.note ? <p className="text-foreground">{step.note}</p> : null}
              {step.via && !upcoming ? <p className="text-muted">{step.via}</p> : null}
            </div>
          </li>
        );
      })}
    </ol>
  );
}

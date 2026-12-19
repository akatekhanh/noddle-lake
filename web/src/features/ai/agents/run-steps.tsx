import { MessageSquare, Wrench } from "lucide-react";
import { Chip, cn } from "@/components/kit";
import type { AgentRunStep } from "@/lib/api/endpoints/ai-agents";
import { formatCount } from "@/lib/format";
import { formatSpanDuration } from "../serving/waterfall";

/** A tool step's arguments as indented JSON. */
export function argumentsText(args: AgentRunStep["arguments"]): string {
  if (args === null || args === undefined) return "";
  return JSON.stringify(args, null, 2);
}

/** One line under a step's name: tokens and tool calls of a model turn, the duration of both kinds. */
export function stepSummary(step: AgentRunStep): string {
  const parts: string[] = [];
  if (step.type === "model") {
    if (step.input_tokens !== undefined || step.output_tokens !== undefined) parts.push(`${formatCount(step.input_tokens ?? 0)} tokens in, ${formatCount(step.output_tokens ?? 0)} out`);
    if (step.tool_calls) parts.push(`asked for ${step.tool_calls} tool call${step.tool_calls === 1 ? "" : "s"}`);
  }
  parts.push(formatSpanDuration(step.duration_ms));
  return parts.join(" - ");
}

/**
 * The steps of one agent run as they arrive: each model turn (tokens, tool
 * calls asked for) and each tool call (arguments, output as the caller got
 * it, status), with durations. A running run shows a waiting line last.
 */
export function RunSteps({ steps, running = false }: { steps: readonly AgentRunStep[]; running?: boolean }) {
  if (steps.length === 0 && !running) return null;
  return (
    <ol aria-label="Run steps" className="flex flex-col gap-1.5 border-l border-border pl-3">
      {steps.map((step) => {
        const Icon = step.type === "tool" ? Wrench : MessageSquare;
        const error = step.status === "error";
        const args = argumentsText(step.arguments);
        return (
          <li key={step.index} aria-label={`Step ${step.index + 1}: ${step.type === "tool" ? "tool" : "model"} ${step.name}${error ? ", error" : ""}`} className="flex flex-col gap-1">
            <div className="flex flex-wrap items-center gap-1.5 text-xs">
              <Icon aria-hidden className={cn("size-3.5 shrink-0", error ? "text-destructive" : "text-muted")} />
              <span className={cn("font-medium break-all", error ? "text-destructive" : "text-ink")}>{step.name}</span>
              <Chip size="sm" tone="outline">
                {step.type === "tool" ? "Tool call" : "Model turn"}
              </Chip>
              {error ? (
                <Chip size="sm" tone="neutral">
                  Error
                </Chip>
              ) : null}
              <span className="text-muted tabular-nums">{stepSummary(step)}</span>
            </div>
            {step.type === "tool" && args ? (
              <div className="flex flex-col gap-0.5">
                <span className="text-[11px] text-muted">Arguments</span>
                <pre aria-label={`Arguments of step ${step.index + 1}`} className="max-h-40 overflow-auto rounded-md bg-subtle px-2 py-1.5 font-mono text-[11px] leading-4 whitespace-pre-wrap text-foreground">
                  {args}
                </pre>
              </div>
            ) : null}
            {step.type === "tool" && step.output ? (
              <div className="flex flex-col gap-0.5">
                <span className="text-[11px] text-muted">{error ? "Error returned to the model" : "Output"}</span>
                <pre
                  aria-label={`Output of step ${step.index + 1}`}
                  className={cn("max-h-48 overflow-auto rounded-md px-2 py-1.5 font-mono text-[11px] leading-4 whitespace-pre-wrap", error ? "bg-destructive/5 text-destructive" : "bg-subtle text-foreground")}
                >
                  {step.output}
                </pre>
              </div>
            ) : null}
          </li>
        );
      })}
      {running ? <li className="text-xs text-muted">Working...</li> : null}
    </ol>
  );
}

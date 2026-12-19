import type { TraceSpan } from "../serving/gateway-client";

// An agent run as recorded in the endpoint's traces table: the root span
// `invoke_agent <endpoint>`, a `chat <endpoint>` span per model turn, an
// `execute_tool <tool>` span per tool call, and a final `respond <endpoint>`
// span whose attributes carry the question and the answer (lake.agent.request,
// lake.agent.response) that the review app and dataset builder show.

export type AgentExchange = {
  /** The last user message of the run, or null when the trace has no respond span. */
  request: string | null;
  /** The final answer. */
  response: string | null;
  finishReason: string | null;
};

function text(value: unknown): string | null {
  if (typeof value === "string") return value;
  if (value === undefined || value === null) return null;
  return JSON.stringify(value);
}

/** The respond span of a run: named `respond ...`, or any span carrying lake.agent.request. */
export function respondSpan(spans: readonly TraceSpan[]): TraceSpan | undefined {
  return spans.find((s) => s.name.startsWith("respond ")) ?? spans.find((s) => s.attributes?.["lake.agent.request"] !== undefined);
}

export function agentExchange(spans: readonly TraceSpan[]): AgentExchange {
  const attributes = respondSpan(spans)?.attributes ?? {};
  return {
    request: text(attributes["lake.agent.request"]),
    response: text(attributes["lake.agent.response"]),
    finishReason: text(attributes["lake.agent.finish_reason"]),
  };
}

export type TraceStep = {
  span: TraceSpan;
  type: "model" | "tool";
  /** The chat endpoint, or the tool. */
  name: string;
  index: number | null;
  error: boolean;
  durationMs: number;
};

function numberOf(value: unknown): number | null {
  const n = typeof value === "number" ? value : typeof value === "string" ? Number(value) : NaN;
  return Number.isFinite(n) ? n : null;
}

/** The model turns and tool calls of a run, in step order (then start time). */
export function traceSteps(spans: readonly TraceSpan[]): TraceStep[] {
  const steps: TraceStep[] = [];
  for (const span of spans) {
    const attributes = span.attributes ?? {};
    const isTool = span.name.startsWith("execute_tool ");
    const isModel = span.name.startsWith("chat ") && attributes["lake.agent.step"] !== undefined;
    if (!isTool && !isModel) continue;
    steps.push({
      span,
      type: isTool ? "tool" : "model",
      name: isTool ? (text(attributes["gen_ai.tool.name"]) ?? span.name.slice("execute_tool ".length)) : span.name.slice("chat ".length),
      index: numberOf(attributes["lake.agent.step"]),
      error: span.status === "ERROR" || attributes["lake.tool.is_error"] === true || attributes["lake.tool.is_error"] === "true",
      durationMs: Math.max(0, span.end_time_us - span.start_time_us) / 1000,
    });
  }
  return steps.sort((a, b) => (a.index ?? 0) - (b.index ?? 0) || a.span.start_time_us - b.span.start_time_us);
}

/** Whether a trace summary's root span is an agent run. */
export function isAgentRoot(rootSpan: string | null | undefined): boolean {
  return (rootSpan ?? "").startsWith("invoke_agent ");
}

import type { TraceAssessment } from "@/lib/api/endpoints/ai-agents";
import type { CreateAssessment } from "@/lib/gateway/ai-agents";

// The review label form and the queue's "labeled" marks as plain data
// (openapi createTraceAssessment and TraceAssessment).

export type LabelDraft = { rating: "up" | "down" | null; rationale: string; expected: string; /** Dataset table to append to; empty: none. */ dataset: string };

export type LabelErrors = { rating?: string; rationale?: string; expected?: string };

export const MAX_RATIONALE = 8000;
export const MAX_EXPECTED = 65_536;
const TRACE_ID = /^[0-9a-f]{32}$/;

export function emptyLabel(): LabelDraft {
  return { rating: null, rationale: "", expected: "", dataset: "" };
}

export function validateLabel(draft: LabelDraft): LabelErrors {
  const errors: LabelErrors = {};
  if (!draft.rating) errors.rating = "Rate the answer: thumbs up or down.";
  if (draft.rationale.length > MAX_RATIONALE) errors.rationale = `At most ${MAX_RATIONALE} characters.`;
  if (draft.expected.length > MAX_EXPECTED) errors.expected = `At most ${MAX_EXPECTED} characters.`;
  return errors;
}

export function isLabelable(traceId: string | null | undefined): traceId is string {
  return TRACE_ID.test(traceId ?? "");
}

/**
 * The createTraceAssessment body of a valid draft. A down-rated answer
 * added to a dataset needs an expected answer to be useful, so it is sent
 * only when given; the request and response travel with the label so the
 * dataset row and the label table hold them.
 */
export function toAssessment(traceId: string, draft: LabelDraft, exchange: { request?: string | null; response?: string | null }): CreateAssessment {
  return {
    trace_id: traceId,
    rating: draft.rating ?? "up",
    rationale: draft.rationale.trim() || null,
    expected_response: draft.expected.trim() || null,
    request: exchange.request ?? null,
    response: exchange.response ?? null,
    dataset: draft.dataset || null,
  };
}

/** The newest label of each trace (labels come newest first, but are not trusted to). */
export function latestLabels(assessments: readonly TraceAssessment[] | undefined): Map<string, TraceAssessment> {
  const latest = new Map<string, TraceAssessment>();
  for (const a of assessments ?? []) {
    const held = latest.get(a.trace_id);
    if (!held || a.at > held.at) latest.set(a.trace_id, a);
  }
  return latest;
}

/** Labels of one trace, newest first. */
export function labelsOf(assessments: readonly TraceAssessment[] | undefined, traceId: string): TraceAssessment[] {
  return (assessments ?? []).filter((a) => a.trace_id === traceId).sort((a, b) => b.at - a.at);
}

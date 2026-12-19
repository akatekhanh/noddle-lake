import type { CreateEvaluationRun } from "@/lib/api/endpoints/ai-agents";
import { needsJudge, newScorer, toScorer, validateScorers, type ScorerDraft, type ScorerErrors } from "./scorers";

// The "New run" form as plain data (openapi createEvaluationRun).

export type RunDraft = {
  datasetId: string;
  candidate: string;
  /** Empty: none (allowed only without LLM judges). */
  judge: string;
  scorers: ScorerDraft[];
  label: string;
  maxRows: string;
  /** Empty: the workspace's default job compute. */
  computeId: string;
};

export type RunErrors = {
  datasetId?: string;
  candidate?: string;
  judge?: string;
  label?: string;
  maxRows?: string;
  scorerList?: string;
  scorers: Record<string, ScorerErrors>;
};

export function runDraft(datasetId = ""): RunDraft {
  return { datasetId, candidate: "", judge: "", scorers: [newScorer("correctness")], label: "", maxRows: "500", computeId: "" };
}

export function validateRun(draft: RunDraft): RunErrors {
  const scorers = validateScorers(draft.scorers);
  const errors: RunErrors = { scorers: scorers.scorers, scorerList: scorers.list };
  if (!draft.datasetId) errors.datasetId = "Pick a dataset.";
  if (!draft.candidate) errors.candidate = "Pick the endpoint to evaluate.";
  if (needsJudge(draft.scorers) && !draft.judge) errors.judge = "LLM judges need a judge endpoint.";
  if (draft.label.length > 100) errors.label = "At most 100 characters.";
  const rows = draft.maxRows.trim();
  if (!/^\d+$/.test(rows) || Number(rows) < 1 || Number(rows) > 5000) errors.maxRows = "A whole number from 1 to 5000.";
  return errors;
}

export function hasRunErrors(errors: RunErrors): boolean {
  return Boolean(errors.datasetId || errors.candidate || errors.judge || errors.label || errors.maxRows || errors.scorerList || Object.keys(errors.scorers).length > 0);
}

/** The createEvaluationRun body of a valid draft; the judge is sent only when a judge scorer uses it. */
export function toRunBody(draft: RunDraft): CreateEvaluationRun {
  return {
    dataset_id: draft.datasetId,
    candidate_endpoint: draft.candidate,
    judge_endpoint: needsJudge(draft.scorers) ? draft.judge : null,
    scorers: draft.scorers.map(toScorer),
    label: draft.label.trim() || null,
    max_rows: Number(draft.maxRows.trim()),
    compute_id: draft.computeId || null,
  };
}

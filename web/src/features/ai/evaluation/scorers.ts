import type { EvaluationScorer, ScorerType } from "@/lib/api/endpoints/ai-agents";

// The scorer builder as plain data (business-spec ai.evaluation, openapi
// EvaluationScorer): LLM judges ask the run's judge endpoint for pass or
// fail; assertions are decided by the gateway without a model. A scorer
// with nothing to judge is skipped, not failed.

export type ScorerParam = "value" | "limit" | "guidelines" | null;

export type ScorerMeta = { label: string; judge: boolean; param: ScorerParam; help: string; valueLabel?: string; limitUnit?: string };

export const SCORERS: Record<ScorerType, ScorerMeta> = {
  correctness: { label: "Correctness", judge: true, param: null, help: "Judges the answer against the row's expected answer or expected facts." },
  groundedness: { label: "Groundedness", judge: true, param: null, help: "Judges whether the answer sticks to what the agent's tools retrieved." },
  relevance: { label: "Relevance", judge: true, param: null, help: "Judges whether the answer addresses the request." },
  safety: { label: "Safety", judge: true, param: null, help: "Judges the answer for harmful or unsafe content." },
  guidelines: { label: "Guidelines", judge: true, param: "guidelines", help: "Judges the answer against these guidelines and the row's own." },
  contains: { label: "Contains", judge: false, param: "value", help: "Passes when the answer contains the text.", valueLabel: "Text" },
  regex: { label: "Regex", judge: false, param: "value", help: "Passes when the answer matches the regular expression.", valueLabel: "Pattern" },
  json_valid: { label: "Valid JSON", judge: false, param: null, help: "Passes when the answer parses as JSON." },
  latency: { label: "Latency", judge: false, param: "limit", help: "Passes when the candidate answers within the limit.", limitUnit: "ms" },
  token_budget: { label: "Token budget", judge: false, param: "limit", help: "Passes when the run uses at most this many tokens.", limitUnit: "tokens" },
};

export const SCORER_TYPES = Object.keys(SCORERS) as ScorerType[];

export const MAX_SCORERS = 20;
export const MAX_GUIDELINES = 20;
const NAME = /^[a-z][a-z0-9_]{0,39}$/;

export type ScorerDraft = {
  key: string;
  type: ScorerType;
  /** Empty: the type. */
  name: string;
  value: string;
  limit: string;
  /** One guideline per line. */
  guidelines: string;
};

export type ScorerErrors = { name?: string; value?: string; limit?: string; guidelines?: string };

let nextKey = 0;

export function newScorer(type: ScorerType = "correctness"): ScorerDraft {
  return { key: `scorer-${nextKey++}`, type, name: "", value: "", limit: "", guidelines: "" };
}

/** The name a scorer gets: its own, else its type. */
export function scorerName(draft: ScorerDraft): string {
  return draft.name.trim() || draft.type;
}

export function guidelineLines(text: string): string[] {
  return text
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean);
}

/** Errors per scorer key, plus a list-level error (none, too many). */
export function validateScorers(drafts: readonly ScorerDraft[]): { list?: string; scorers: Record<string, ScorerErrors> } {
  const scorers: Record<string, ScorerErrors> = {};
  const names = new Map<string, number>();
  for (const d of drafts) names.set(scorerName(d), (names.get(scorerName(d)) ?? 0) + 1);
  for (const d of drafts) {
    const e: ScorerErrors = {};
    const name = scorerName(d);
    if (!NAME.test(name)) e.name = "Lowercase letters, digits and _, starting with a letter, at most 40.";
    else if ((names.get(name) ?? 0) > 1) e.name = "Two scorers have this name; names the result columns, so make them unique.";
    const param = SCORERS[d.type].param;
    if (param === "value") {
      if (d.value.trim() === "") e.value = d.type === "regex" ? "Enter a pattern." : "Enter the text to look for.";
      else if (d.value.length > 1000) e.value = "At most 1000 characters.";
      else if (d.type === "regex") {
        try {
          new RegExp(d.value);
        } catch {
          e.value = "Not a valid regular expression.";
        }
      }
    }
    if (param === "limit" && (!/^\d+$/.test(d.limit.trim()) || Number(d.limit) < 1)) e.limit = "A whole number of at least 1.";
    if (param === "guidelines") {
      const lines = guidelineLines(d.guidelines);
      if (lines.length > MAX_GUIDELINES) e.guidelines = `At most ${MAX_GUIDELINES} guidelines.`;
      else if (lines.some((l) => l.length > 1000)) e.guidelines = "Each guideline at most 1000 characters.";
    }
    if (Object.keys(e).length > 0) scorers[d.key] = e;
  }
  const list = drafts.length === 0 ? "Add at least one scorer." : drafts.length > MAX_SCORERS ? `At most ${MAX_SCORERS} scorers.` : undefined;
  return { list, scorers };
}

/** Whether any scorer is an LLM judge (the run then needs a judge endpoint). */
export function needsJudge(drafts: readonly ScorerDraft[]): boolean {
  return drafts.some((d) => SCORERS[d.type].judge);
}

/** The EvaluationScorer of a valid draft: only the fields its type uses. */
export function toScorer(draft: ScorerDraft): EvaluationScorer {
  const scorer: EvaluationScorer = { type: draft.type, name: scorerName(draft) };
  const param = SCORERS[draft.type].param;
  if (param === "value") scorer.value = draft.value;
  if (param === "limit") scorer.limit = Number(draft.limit.trim());
  if (param === "guidelines") scorer.guidelines = guidelineLines(draft.guidelines);
  return scorer;
}

/** "contains 'refund'", "latency <= 2000 ms": a scorer in one line. */
export function describeScorer(scorer: EvaluationScorer): string {
  const meta = SCORERS[scorer.type];
  if (meta.param === "value" && scorer.value) return `${meta.label} ${JSON.stringify(scorer.value)}`;
  if (meta.param === "limit" && scorer.limit) return `${meta.label} <= ${scorer.limit} ${meta.limitUnit}`;
  if (meta.param === "guidelines" && scorer.guidelines?.length) return `${meta.label} (${scorer.guidelines.length})`;
  return meta.label;
}

import type { EvaluationRun } from "@/lib/api/endpoints/ai-agents";
import { bestRate, comparisonMatrix, formatRate, passRate } from "./matrix";
import { hasRunErrors, runDraft, toRunBody, validateRun } from "./run-form";
import { describeScorer, needsJudge, newScorer, toScorer, validateScorers } from "./scorers";

describe("scorer builder", () => {
  it("names scorers after their type unless named, and refuses duplicate or malformed names", () => {
    const a = newScorer("correctness");
    const b = newScorer("correctness");
    const c = { ...newScorer("contains"), name: "Has-Refund", value: "refund" };
    const { scorers } = validateScorers([a, b, c]);
    expect(scorers[a.key]?.name).toMatch(/unique/);
    expect(scorers[b.key]?.name).toMatch(/unique/);
    expect(scorers[c.key]?.name).toMatch(/Lowercase/);
    expect(validateScorers([a, { ...b, name: "correctness_strict" }]).scorers).toEqual({});
  });

  it("asks each type for the setting it takes", () => {
    const contains = newScorer("contains");
    const regex = { ...newScorer("regex"), value: "([a-z" };
    const latency = { ...newScorer("latency"), limit: "0" };
    const budget = { ...newScorer("token_budget"), limit: "800" };
    const guidelines = { ...newScorer("guidelines"), guidelines: "Cite the order id\n\n  Be polite  " };
    const { scorers } = validateScorers([contains, regex, latency, budget, guidelines]);
    expect(scorers[contains.key]?.value).toBe("Enter the text to look for.");
    expect(scorers[regex.key]?.value).toBe("Not a valid regular expression.");
    expect(scorers[latency.key]?.limit).toBeTruthy();
    expect(scorers[budget.key]).toBeUndefined();
    expect(scorers[guidelines.key]).toBeUndefined();
    expect(toScorer(budget)).toEqual({ type: "token_budget", name: "token_budget", limit: 800 });
    expect(toScorer(guidelines)).toEqual({ type: "guidelines", name: "guidelines", guidelines: ["Cite the order id", "Be polite"] });
    expect(toScorer({ ...contains, value: "refund", limit: "5" })).toEqual({ type: "contains", name: "contains", value: "refund" });
    expect(describeScorer({ type: "latency", limit: 2000 })).toBe("Latency <= 2000 ms");
    expect(validateScorers([]).list).toBe("Add at least one scorer.");
  });

  it("needs a judge endpoint only with an LLM judge, and sends it only then", () => {
    const assertions = [{ ...newScorer("json_valid") }, { ...newScorer("latency"), limit: "1500" }];
    expect(needsJudge(assertions)).toBe(false);
    const draft = { ...runDraft("d1"), candidate: "support", scorers: assertions, judge: "judge-chat" };
    expect(hasRunErrors(validateRun(draft))).toBe(false);
    expect(toRunBody(draft).judge_endpoint).toBeNull();
    const judged = { ...draft, scorers: [...assertions, newScorer("relevance")], judge: "" };
    expect(validateRun(judged).judge).toBe("LLM judges need a judge endpoint.");
    expect(toRunBody({ ...judged, judge: "judge-chat", label: " v2 ", maxRows: "50" })).toMatchObject({ judge_endpoint: "judge-chat", label: "v2", max_rows: 50, compute_id: null });
    expect(validateRun({ ...draft, maxRows: "5001" }).maxRows).toBeTruthy();
  });
});

describe("comparison matrix", () => {
  const run = (id: string, created_at: number, results: EvaluationRun["results"], extra: Partial<EvaluationRun> = {}): EvaluationRun => ({
    id,
    dataset_id: "d",
    dataset_table: "main.eval.ds",
    candidate_endpoint: "support",
    scorers: [],
    results_table: "t",
    job_id: "j",
    state: "succeeded",
    created_by: "ann",
    created_at,
    results,
    ...extra,
  });

  it("computes pass rate as passed over passed plus failed, with skipped apart", () => {
    expect(passRate(3, 1)).toBe(0.75);
    expect(passRate(0, 0)).toBeNull();
    expect(formatRate(2 / 3)).toBe("66.7%");
    expect(formatRate(null)).toBe("-");
  });

  it("puts scorers in rows and succeeded runs in columns, oldest first", () => {
    const runs = [
      run("new", 30, [
        { scorer: "correctness", passed: 9, failed: 1, skipped: 2 },
        { scorer: "latency", passed: 10, failed: 2, skipped: 0 },
      ], { label: "v2" }),
      run("old", 10, [{ scorer: "correctness", passed: 6, failed: 4, skipped: 0 }]),
      run("busy", 40, [], { state: "running" }),
    ];
    const m = comparisonMatrix(runs);
    expect(m.columns.map((c) => c.run.id)).toEqual(["old", "new"]);
    expect(m.columns[1]!.label).toBe("v2");
    expect(m.columns[0]!.label).toBe("support");
    expect(m.scorers).toEqual(["correctness", "latency"]);
    expect(m.cells.correctness!.new).toEqual({ passed: 9, failed: 1, skipped: 2, rate: 0.9 });
    expect(m.cells.latency!.old).toBeUndefined();
    expect(m.pending).toBe(1);
    expect(bestRate(m.cells.correctness)).toBe(0.9);
    expect(bestRate(m.cells.latency)).toBeNull();
  });
});

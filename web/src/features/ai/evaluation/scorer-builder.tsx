import { Plus, Trash2 } from "lucide-react";
import { Button, Chip, Input, Select, Textarea } from "@/components/kit";
import type { ScorerType } from "@/lib/api/endpoints/ai-agents";
import { MAX_SCORERS, newScorer, SCORER_TYPES, SCORERS, type ScorerDraft, type ScorerErrors } from "./scorers";

type Props = {
  scorers: ScorerDraft[];
  errors: Record<string, ScorerErrors>;
  listError?: string;
  onChange: (scorers: ScorerDraft[]) => void;
};

function Problem({ text }: { text?: string }) {
  return text ? (
    <p role="alert" className="text-xs text-destructive">
      {text}
    </p>
  ) : null;
}

/**
 * The scorers of a run: each a type, an optional name (unique; it names the
 * result columns) and the setting its type takes - a text or pattern, a
 * limit, or guidelines. Judges and assertions are marked.
 */
export function ScorerBuilder({ scorers, errors, listError, onChange }: Props) {
  const patch = (key: string, change: Partial<ScorerDraft>) => onChange(scorers.map((s) => (s.key === key ? { ...s, ...change } : s)));
  return (
    <fieldset className="flex flex-col gap-2">
      <legend className="mb-1 text-xs font-medium text-foreground">Scorers</legend>
      <ol aria-label="Scorers" className="flex flex-col gap-2">
        {scorers.map((scorer, i) => {
          const meta = SCORERS[scorer.type];
          const err = errors[scorer.key] ?? {};
          const n = i + 1;
          return (
            <li key={scorer.key} className="flex flex-col gap-1.5 rounded-md border border-border p-2.5">
              <div className="grid grid-cols-1 gap-2 sm:grid-cols-[10rem_minmax(0,1fr)_auto]">
                <Select
                  aria-label={`Scorer ${n} type`}
                  value={scorer.type}
                  onValueChange={(value) => patch(scorer.key, { type: value as ScorerType })}
                  options={SCORER_TYPES.map((t) => ({ value: t, label: SCORERS[t].label, hint: SCORERS[t].judge ? "judge" : undefined }))}
                />
                <Input aria-label={`Scorer ${n} name`} className="font-mono" placeholder={scorer.type} value={scorer.name} aria-invalid={err.name ? true : undefined} onChange={(e) => patch(scorer.key, { name: e.target.value })} />
                <Button size="sm" variant="ghost" icon={Trash2} iconOnly aria-label={`Remove scorer ${n}`} onClick={() => onChange(scorers.filter((s) => s.key !== scorer.key))} />
              </div>
              <p className="flex flex-wrap items-center gap-1.5 text-[11px] text-muted">
                <Chip size="sm" tone="outline">
                  {meta.judge ? "LLM judge" : "Assertion"}
                </Chip>
                {meta.help}
              </p>
              <Problem text={err.name} />
              {meta.param === "value" ? (
                <>
                  <Input
                    aria-label={`Scorer ${n} ${meta.valueLabel?.toLowerCase() ?? "value"}`}
                    className={scorer.type === "regex" ? "font-mono" : undefined}
                    placeholder={meta.valueLabel}
                    value={scorer.value}
                    aria-invalid={err.value ? true : undefined}
                    onChange={(e) => patch(scorer.key, { value: e.target.value })}
                  />
                  <Problem text={err.value} />
                </>
              ) : null}
              {meta.param === "limit" ? (
                <>
                  <div className="flex items-center gap-2">
                    <Input
                      aria-label={`Scorer ${n} limit`}
                      inputMode="numeric"
                      className="w-32"
                      value={scorer.limit}
                      aria-invalid={err.limit ? true : undefined}
                      onChange={(e) => patch(scorer.key, { limit: e.target.value })}
                    />
                    <span className="text-xs text-muted">{meta.limitUnit}</span>
                  </div>
                  <Problem text={err.limit} />
                </>
              ) : null}
              {meta.param === "guidelines" ? (
                <>
                  <Textarea
                    aria-label={`Scorer ${n} guidelines`}
                    rows={3}
                    placeholder="One guideline per line, e.g. Answers cite the order id."
                    value={scorer.guidelines}
                    onChange={(e) => patch(scorer.key, { guidelines: e.target.value })}
                  />
                  <Problem text={err.guidelines} />
                </>
              ) : null}
            </li>
          );
        })}
      </ol>
      <div className="flex items-center gap-2">
        <Button size="sm" icon={Plus} disabled={scorers.length >= MAX_SCORERS} onClick={() => onChange([...scorers, newScorer(scorers.length === 0 ? "correctness" : "relevance")])}>
          Add scorer
        </Button>
        <span className="text-xs text-muted tabular-nums">
          {scorers.length} of {MAX_SCORERS}
        </span>
      </div>
      <Problem text={listError} />
    </fieldset>
  );
}

"use client";

import { CheckCircle2, Play, Plus, Trash2, XCircle } from "lucide-react";
import { Button, Card, EmptyState, Field, Input, StatTile, Textarea } from "@/components/kit";
import { GatedButton } from "@/components/patterns";
import type { QaBenchmark, QaSpace } from "../api";
import { refusalCue } from "../model";
import { passRate } from "../score";
import type { SpaceDraft } from "../space/use-draft";
import { useBenchmarkRun, type BenchmarkRow } from "./use-benchmark-run";

// Benchmarks: questions with the SQL that answers them right. "Run
// benchmarks" answers each as the curator and compares the result sets
// (score.ts); per-row pass or fail with the reason, and the pass rate.
// Runs use the saved definition, so unsaved changes must be saved first.

const MAX_BENCHMARKS = 50;

function BenchmarkEditor({ b, index, onChange, onRemove }: { b: QaBenchmark; index: number; onChange: (b: QaBenchmark) => void; onRemove: () => void }) {
  return (
    <Card>
      <div role="group" aria-label={`Benchmark ${index + 1}`} className="flex flex-col gap-3">
        <div className="flex items-start gap-2">
          <div className="flex-1">
            <Field id={`qa-bm-${index}-question`} label="Question">
              <Input id={`qa-bm-${index}-question`} maxLength={1000} value={b.question} onChange={(e) => onChange({ ...b, question: e.target.value })} />
            </Field>
          </div>
          <Button size="xs" variant="ghost" iconOnly icon={Trash2} aria-label={`Remove benchmark ${index + 1}`} onClick={onRemove} />
        </div>
        <Field id={`qa-bm-${index}-sql`} label="Expected SQL" hint="End it with ORDER BY when the row order matters.">
          <Textarea id={`qa-bm-${index}-sql`} mono rows={3} maxLength={20000} value={b.expected_sql} onChange={(e) => onChange({ ...b, expected_sql: e.target.value })} />
        </Field>
      </div>
    </Card>
  );
}

function ResultRow({ row }: { row: BenchmarkRow }) {
  const s = row.score;
  return (
    <li aria-label={`Benchmark ${row.index + 1} result`} className="flex flex-col gap-1 px-3 py-2">
      <div className="flex items-center gap-2">
        {s === null ? (
          <span className="text-xs text-muted">Running...</span>
        ) : s.pass ? (
          <span className="inline-flex items-center gap-1 text-xs font-medium text-ink">
            <CheckCircle2 aria-hidden className="size-3.5 text-accent" /> Pass
          </span>
        ) : (
          <span className="inline-flex items-center gap-1 text-xs font-medium text-destructive">
            <XCircle aria-hidden className="size-3.5" /> Fail
          </span>
        )}
        <span className="min-w-0 flex-1 break-words text-body text-ink">{row.question}</span>
        {row.trusted ? <span className="text-2xs text-muted">trusted</span> : null}
      </div>
      {s && !s.pass && s.reason ? <p className="text-xs text-foreground">{s.reason}</p> : null}
      {row.generated_sql ? (
        <details>
          <summary className="cursor-pointer text-2xs text-muted">Generated SQL</summary>
          <pre className="mt-1 font-mono text-2xs whitespace-pre-wrap text-foreground">{row.generated_sql}</pre>
        </details>
      ) : null}
    </li>
  );
}

export function BenchmarksTab({ space, draft }: { space: QaSpace; draft: SpaceDraft }) {
  const def = draft.def;
  const list = def.benchmarks ?? [];
  const set = (benchmarks: QaBenchmark[]) => draft.change({ ...def, benchmarks });
  const bench = useBenchmarkRun(space.id, space.definition);
  const saved = space.definition.benchmarks ?? [];
  const reason = draft.dirty
    ? "Save your changes first; a run uses the saved definition."
    : saved.length === 0
      ? "Add and save at least one benchmark."
      : !space.definition.warehouse_id
        ? "Pick a SQL warehouse in the Data tab first."
        : "";
  const scores = bench.rows?.flatMap((r) => (r.score ? [r.score] : [])) ?? [];
  const rate = passRate(scores);
  const cue = bench.error ? refusalCue(bench.error) : null;
  return (
    <div className="flex max-w-4xl flex-col gap-6">
      <section aria-label="Benchmark run" className="flex flex-col gap-3">
        <div className="flex flex-wrap items-center gap-2">
          <GatedButton allowed={reason === ""} reason={reason} variant="primary" icon={Play} loading={bench.running} onClick={() => void bench.run()}>
            Run benchmarks
          </GatedButton>
          <p className="text-xs text-muted">Generated and expected SQL both run with your access; nothing is stored.</p>
        </div>
        {cue ? (
          <div role="note" className="rounded-md border border-border bg-subtle px-3 py-2 text-xs text-foreground">
            <p className="font-medium text-ink">{cue.title}</p>
            <p>{cue.detail}</p>
          </div>
        ) : null}
        {bench.rows ? (
          <>
            <div className="grid max-w-md grid-cols-2 gap-3">
              <StatTile label="Pass rate" value={rate === null ? "-" : `${Math.round(rate * 100)}%`} />
              <StatTile label="Passed" value={`${scores.filter((s) => s.pass).length} / ${bench.rows.length}`} />
            </div>
            <ul aria-label="Benchmark results" className="flex flex-col divide-y divide-border rounded-md border border-border bg-surface">
              {bench.rows.map((r) => (
                <ResultRow key={r.index} row={r} />
              ))}
            </ul>
          </>
        ) : null}
      </section>
      <section aria-label="Benchmarks" className="flex flex-col gap-3">
        <div className="flex items-center justify-between gap-2">
          <h3 className="text-body font-medium text-ink">Benchmarks</h3>
          <Button size="sm" icon={Plus} disabled={list.length >= MAX_BENCHMARKS} onClick={() => set([...list, { question: "", expected_sql: "" }])}>
            Add benchmark
          </Button>
        </div>
        {list.length === 0 ? <EmptyState kind="no-data" compact description="No benchmarks yet. Add questions with the SQL that answers them right." /> : null}
        {list.map((b, i) => (
          <BenchmarkEditor key={i} b={b} index={i} onChange={(next) => set(list.map((x, j) => (j === i ? next : x)))} onRemove={() => set(list.filter((_, j) => j !== i))} />
        ))}
      </section>
    </div>
  );
}

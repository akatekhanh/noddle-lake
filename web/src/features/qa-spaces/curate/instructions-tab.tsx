"use client";

import { Plus, Trash2 } from "lucide-react";
import { Button, Card, EmptyState, Field, Input, Select, Textarea } from "@/components/kit";
import type { QaParameterType, QaTrustedParameter, QaTrustedQuery } from "../api";
import type { SpaceDraft } from "../space/use-draft";

// Instructions (free text the model reads with every question) and trusted
// queries: a question, its SQL with :name parameters and their types and
// defaults. A question that closely matches a trusted query's question is
// answered with that query, without a model, and marked Trusted.

const MAX_TRUSTED = 50;
const MAX_PARAMS = 10;
const PARAM_TYPES: { value: QaParameterType; label: string }[] = [
  { value: "string", label: "String" },
  { value: "number", label: "Number" },
  { value: "date", label: "Date" },
];

function ParameterRow({ p, index, onChange, onRemove }: { p: QaTrustedParameter; index: number; onChange: (p: QaTrustedParameter) => void; onRemove: () => void }) {
  return (
    <div className="grid grid-cols-[minmax(0,1fr)_120px_minmax(0,1fr)_auto] items-center gap-2">
      <Input aria-label={`Parameter ${index + 1} name`} mono placeholder="name" value={p.name} onChange={(e) => onChange({ ...p, name: e.target.value })} />
      <Select aria-label={`Parameter ${index + 1} type`} size="sm" value={p.type} onValueChange={(v) => onChange({ ...p, type: v as QaParameterType })} options={PARAM_TYPES} />
      <Input aria-label={`Parameter ${index + 1} default`} placeholder="default" value={p.default ?? ""} onChange={(e) => onChange({ ...p, default: e.target.value || null })} />
      <Button size="xs" variant="ghost" iconOnly icon={Trash2} aria-label={`Remove parameter ${p.name || index + 1}`} onClick={onRemove} />
    </div>
  );
}

function TrustedQueryCard({ q, index, onChange, onRemove }: { q: QaTrustedQuery; index: number; onChange: (q: QaTrustedQuery) => void; onRemove: () => void }) {
  const params = q.parameters ?? [];
  const setParams = (parameters: QaTrustedParameter[]) => onChange({ ...q, parameters });
  return (
    <Card>
      <div className="flex flex-col gap-3" aria-label={`Trusted query ${index + 1}`} role="group">
        <div className="flex items-start gap-2">
          <div className="flex-1">
            <Field id={`qa-tq-${index}-question`} label="Question">
              <Input id={`qa-tq-${index}-question`} maxLength={1000} value={q.question} onChange={(e) => onChange({ ...q, question: e.target.value })} />
            </Field>
          </div>
          <Button size="xs" variant="ghost" iconOnly icon={Trash2} aria-label={`Remove trusted query ${index + 1}`} onClick={onRemove} />
        </div>
        <Field id={`qa-tq-${index}-sql`} label="SQL" hint="Name parameters as :name.">
          <Textarea id={`qa-tq-${index}-sql`} mono rows={4} maxLength={20000} value={q.sql} onChange={(e) => onChange({ ...q, sql: e.target.value })} />
        </Field>
        <div className="flex flex-col gap-2">
          <span className="text-xs font-medium text-foreground">Parameters</span>
          {params.map((p, i) => (
            <ParameterRow
              key={i}
              p={p}
              index={i}
              onChange={(next) => setParams(params.map((x, j) => (j === i ? next : x)))}
              onRemove={() => setParams(params.filter((_, j) => j !== i))}
            />
          ))}
          <div>
            <Button size="xs" variant="ghost" icon={Plus} disabled={params.length >= MAX_PARAMS} onClick={() => setParams([...params, { name: "", type: "string", default: null }])}>
              Add parameter
            </Button>
          </div>
        </div>
      </div>
    </Card>
  );
}

export function InstructionsTab({ draft }: { draft: SpaceDraft }) {
  const def = draft.def;
  const trusted = def.trusted_queries ?? [];
  const setTrusted = (trusted_queries: QaTrustedQuery[]) => draft.change({ ...def, trusted_queries });
  return (
    <div className="flex max-w-4xl flex-col gap-6">
      <Field id="qa-instructions" label="Instructions" optional hint="How to read this data: business terms, default filters, units. Sent with every question.">
        <Textarea id="qa-instructions" rows={6} maxLength={20000} value={def.instructions ?? ""} onChange={(e) => draft.change({ ...def, instructions: e.target.value || null })} />
      </Field>
      <section className="flex flex-col gap-3" aria-label="Trusted queries">
        <div className="flex items-center justify-between gap-2">
          <div>
            <h3 className="text-body font-medium text-ink">Trusted queries</h3>
            <p className="text-xs text-muted">A matching question is answered with the query as written, without the model, and marked Trusted.</p>
          </div>
          <Button size="sm" icon={Plus} disabled={trusted.length >= MAX_TRUSTED} onClick={() => setTrusted([...trusted, { question: "", sql: "", parameters: [] }])}>
            Add trusted query
          </Button>
        </div>
        {trusted.length === 0 ? <EmptyState kind="no-data" compact description="No trusted queries yet." /> : null}
        {trusted.map((q, i) => (
          <TrustedQueryCard key={i} q={q} index={i} onChange={(next) => setTrusted(trusted.map((x, j) => (j === i ? next : x)))} onRemove={() => setTrusted(trusted.filter((_, j) => j !== i))} />
        ))}
      </section>
    </div>
  );
}

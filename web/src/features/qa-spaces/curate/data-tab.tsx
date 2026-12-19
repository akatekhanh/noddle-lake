"use client";

import { Plus, Trash2 } from "lucide-react";
import { useState } from "react";
import { Button, Card, EmptyState, Input } from "@/components/kit";
import type { SpaceDraft } from "../space/use-draft";
import { AssetsEditor } from "./assets-editor";
import { SettingsFields } from "./settings-fields";

// Curator tabs over the shared draft: Data (settings and assets) and
// Sample questions (at most 10, shown to askers as chips).

export function DataTab({ draft }: { draft: SpaceDraft }) {
  const def = draft.def;
  return (
    <div className="flex max-w-3xl flex-col gap-6">
      <section className="flex flex-col gap-2" aria-label="Data">
        <h3 className="text-body font-medium text-ink">Data</h3>
        <p className="text-xs text-muted">Answers are grounded only in the assets each asker may browse; the others are left out and never named.</p>
        <AssetsEditor assets={def.assets ?? []} onChange={(assets) => draft.change({ ...def, assets })} />
      </section>
      <section className="flex flex-col gap-2" aria-label="Settings">
        <h3 className="text-body font-medium text-ink">Settings</h3>
        <Card>
          <SettingsFields def={def} onChange={draft.change} idPrefix="qa-edit" />
        </Card>
      </section>
    </div>
  );
}

const MAX_SAMPLES = 10;

export function SamplesTab({ draft }: { draft: SpaceDraft }) {
  const def = draft.def;
  const samples = def.sample_questions ?? [];
  const [text, setText] = useState("");
  const set = (sample_questions: string[]) => draft.change({ ...def, sample_questions });
  const trimmed = text.trim();
  const add = () => {
    if (!trimmed || samples.includes(trimmed) || samples.length >= MAX_SAMPLES) return;
    set([...samples, trimmed]);
    setText("");
  };
  return (
    <div className="flex max-w-3xl flex-col gap-3">
      <p className="text-xs text-muted">Shown to askers as clickable chips in an empty conversation (at most {MAX_SAMPLES}).</p>
      {samples.length === 0 ? (
        <EmptyState kind="no-data" compact description="No sample questions yet." />
      ) : (
        <ul aria-label="Sample questions" className="flex flex-col divide-y divide-border rounded-md border border-border">
          {samples.map((q, i) => (
            <li key={`${i}-${q}`} className="flex items-center gap-2 px-3 py-1.5">
              <Input aria-label={`Sample question ${i + 1}`} maxLength={500} value={q} onChange={(e) => set(samples.map((x, j) => (j === i ? e.target.value : x)))} />
              <Button size="xs" variant="ghost" iconOnly icon={Trash2} aria-label={`Remove sample question ${i + 1}`} onClick={() => set(samples.filter((_, j) => j !== i))} />
            </li>
          ))}
        </ul>
      )}
      <form
        className="flex items-center gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          add();
        }}
      >
        <Input aria-label="New sample question" maxLength={500} placeholder="What were the top 5 products by revenue last month?" value={text} onChange={(e) => setText(e.target.value)} />
        <Button type="submit" icon={Plus} disabled={!trimmed || samples.includes(trimmed) || samples.length >= MAX_SAMPLES}>
          Add
        </Button>
      </form>
    </div>
  );
}

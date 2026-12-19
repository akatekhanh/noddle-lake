"use client";

import { Save } from "lucide-react";
import { Button, ErrorBanner } from "@/components/kit";
import type { SpaceDraft } from "../space/use-draft";

/** Unsaved changes of the curator tabs: problems that block saving, Discard and Save (the whole definition). */
export function SaveBar({ draft }: { draft: SpaceDraft }) {
  if (!draft.dirty && !draft.error) return null;
  return (
    <div className="sticky bottom-0 z-10 flex flex-col gap-2 border-t border-border bg-background py-3">
      {draft.error ? <ErrorBanner error={draft.error} /> : null}
      {draft.problems.length > 0 ? (
        <ul role="note" aria-label="Problems" className="list-disc pl-5 text-xs text-destructive">
          {draft.problems.map((p) => (
            <li key={p}>{p}</li>
          ))}
        </ul>
      ) : null}
      <div className="flex items-center justify-end gap-2">
        <span className="mr-auto text-xs text-muted">{draft.dirty ? "Unsaved changes" : null}</span>
        <Button variant="ghost" onClick={draft.discard} disabled={draft.saving}>
          Discard
        </Button>
        <Button variant="primary" icon={Save} loading={draft.saving} disabled={!draft.dirty || draft.problems.length > 0} onClick={draft.save}>
          Save
        </Button>
      </div>
    </div>
  );
}

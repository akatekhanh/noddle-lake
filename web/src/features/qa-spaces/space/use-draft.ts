"use client";

import { useState } from "react";
import type { QaDefinition, QaSpace } from "../api";
import { cleanDefinition, definitionProblems } from "../model";
import { useUpdateQaSpace } from "../queries";

// The curator's working copy of the definition, shared by the curator
// tabs. Saving sends the whole definition (updateQaSpace); a newer saved
// version (another save) replaces an unchanged copy.

export function useSpaceDraft(space: QaSpace) {
  const [state, setState] = useState<{ base: number; def: QaDefinition; dirty: boolean }>({ base: space.updated_at, def: space.definition, dirty: false });
  const update = useUpdateQaSpace(space.id);
  // A newer saved version replaces a copy without unsaved changes (render-time reset).
  if (state.base !== space.updated_at && !state.dirty) setState({ base: space.updated_at, def: space.definition, dirty: false });
  const def = state.def;
  const problems = definitionProblems(def);
  return {
    def,
    dirty: state.dirty,
    problems,
    saving: update.isPending,
    error: update.error,
    change: (next: QaDefinition) => setState((s) => ({ ...s, def: next, dirty: true })),
    discard: () => {
      update.reset();
      setState({ base: space.updated_at, def: space.definition, dirty: false });
    },
    save: () => {
      if (problems.length > 0) return;
      update.mutate(cleanDefinition(def), { onSuccess: (saved) => setState({ base: saved.updated_at, def: saved.definition, dirty: false }) });
    },
  };
}

export type SpaceDraft = ReturnType<typeof useSpaceDraft>;

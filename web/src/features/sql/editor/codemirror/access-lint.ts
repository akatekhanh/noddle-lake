import { forEachDiagnostic, linter, lintGutter, setDiagnosticsEffect, type Diagnostic } from "@codemirror/lint";
import type { EditorState, Extension } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { accessDiagnostics } from "../../access/access-lint";
import type { AccessResolver } from "../../access/table-access";
import type { NameContext } from "../../access/table-refs";
import { parsedSql } from "./sql-language";

// The access linter (architecture.yaml web_app.access_cues.sql_editor): as
// the user types (debounced), every table the text names is resolved for
// the caller and marked when they cannot resolve it (error) or lack SELECT,
// or MODIFY on a write target (warning). Hover shows the sentence, the
// gutter a small marker; the editor reports the summary for the Run button.

export type AccessLintDeps = {
  /** The tab's default catalog and schema; null turns linting off (the serving target: marts are not catalog tables). */
  context: () => NameContext | null;
  resolve: AccessResolver;
  /** The diagnostics changed. */
  onSummary?: (summary: AccessSummary) => void;
};

export type AccessSummary = { errors: number; warnings: number; messages: string[] };

/** Typing pause before the tables are looked up. */
export const ACCESS_LINT_DELAY_MS = 500;

const SOURCE = "Access";

/** The access diagnostics currently shown in `state`. */
export function accessSummary(state: EditorState): AccessSummary {
  const summary: AccessSummary = { errors: 0, warnings: 0, messages: [] };
  forEachDiagnostic(state, (d) => {
    if (d.source !== SOURCE) return;
    if (d.severity === "error") summary.errors += 1;
    else summary.warnings += 1;
    if (!summary.messages.includes(d.message)) summary.messages.push(d.message);
  });
  return summary;
}

export function accessLint(deps: AccessLintDeps): Extension {
  return [
    linter(
      async (view): Promise<Diagnostic[]> => {
        const context = deps.context();
        if (!context) return [];
        const found = await accessDiagnostics(view.state.doc.toString(), context, deps.resolve, parsedSql(view.state).tokens);
        return found.map((d) => ({ from: d.from, to: d.to, severity: d.severity, message: d.message, source: SOURCE }));
      },
      { delay: ACCESS_LINT_DELAY_MS },
    ),
    lintGutter(),
    EditorView.updateListener.of((update) => {
      if (deps.onSummary && update.transactions.some((tr) => tr.effects.some((e) => e.is(setDiagnosticsEffect)))) deps.onSummary(accessSummary(update.state));
    }),
  ];
}

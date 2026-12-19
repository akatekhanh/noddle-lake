import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { indentOnInput } from "@codemirror/language";
import { lintGutter, setDiagnostics, type Diagnostic } from "@codemirror/lint";
import { highlightSelectionMatches, search, searchKeymap } from "@codemirror/search";
import { Annotation, Compartment, EditorState } from "@codemirror/state";
import { drawSelection, EditorView, highlightActiveLine, highlightActiveLineGutter, highlightSpecialChars, keymap, lineNumbers } from "@codemirror/view";
import { sqlEditorTheme } from "@/features/sql/editor/codemirror/theme";

// The metric view definition editor: CodeMirror 6 (ADR-033) with the SQL
// editor's palette theme, no language mode (YAML is plain text here), and
// validation problems as line diagnostics. Created imperatively so the page
// loads CodeMirror as its own chunk, as the SQL editor does.

export type YamlProblem = { line: number | null; message: string };

export type YamlEditorInstance = {
  view: EditorView;
  /** Replaces the text from outside (reset to the saved definition); not reported back. */
  setDoc: (text: string) => void;
  setReadOnly: (readOnly: boolean) => void;
  /** Marks problems on their lines (0-based); a problem without a line marks nothing. */
  setProblems: (problems: YamlProblem[]) => void;
  /** Moves the cursor to a line (0-based) and focuses. */
  revealLine: (line: number) => void;
  destroy: () => void;
};

type Options = { doc: string; label: string; readOnly: boolean; describedBy?: string; onDoc: (text: string) => void };

const external = Annotation.define<boolean>();

export function createYamlEditor(parent: HTMLElement, options: Options): YamlEditorInstance {
  const editable = new Compartment();
  const editableExtensions = (readOnly: boolean) => [EditorState.readOnly.of(readOnly), EditorView.editable.of(!readOnly)];
  const state = EditorState.create({
    doc: options.doc,
    extensions: [
      lineNumbers(),
      highlightActiveLineGutter(),
      highlightActiveLine(),
      highlightSpecialChars(),
      history(),
      drawSelection(),
      indentOnInput(),
      highlightSelectionMatches(),
      search({ top: true }),
      lintGutter(),
      EditorState.tabSize.of(2),
      keymap.of([indentWithTab, ...searchKeymap, ...historyKeymap, ...defaultKeymap]),
      editable.of(editableExtensions(options.readOnly)),
      sqlEditorTheme,
      EditorView.contentAttributes.of({
        "aria-label": options.label,
        tabindex: "0",
        ...(options.describedBy ? { "aria-describedby": options.describedBy } : {}),
      }),
      EditorView.updateListener.of((update) => {
        if (update.docChanged && !update.transactions.some((tr) => tr.annotation(external))) options.onDoc(update.state.doc.toString());
      }),
    ],
  });
  const view = new EditorView({ state, parent });

  return {
    view,
    setDoc: (text) => {
      const current = view.state.doc.toString();
      if (text === current) return;
      view.dispatch({ changes: { from: 0, to: current.length, insert: text }, annotations: external.of(true) });
    },
    setReadOnly: (readOnly) => view.dispatch({ effects: editable.reconfigure(editableExtensions(readOnly)) }),
    setProblems: (problems) => {
      const doc = view.state.doc;
      const diagnostics: Diagnostic[] = problems.flatMap((p) => {
        if (p.line === null || p.line >= doc.lines) return [];
        const line = doc.line(p.line + 1);
        return [{ from: line.from, to: Math.max(line.from, line.to), severity: "error" as const, message: p.message }];
      });
      view.dispatch(setDiagnostics(view.state, diagnostics));
    },
    revealLine: (line) => {
      const doc = view.state.doc;
      const target = doc.line(Math.min(Math.max(line + 1, 1), doc.lines));
      view.dispatch({ selection: { anchor: target.from, head: target.to }, scrollIntoView: true });
      view.focus();
    },
    destroy: () => view.destroy(),
  };
}

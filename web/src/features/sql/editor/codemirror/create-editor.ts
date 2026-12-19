import { closeCompletion, completionKeymap } from "@codemirror/autocomplete";
import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { bracketMatching, foldGutter, foldKeymap, indentOnInput } from "@codemirror/language";
import { forceLinting } from "@codemirror/lint";
import { highlightSelectionMatches, search, searchKeymap } from "@codemirror/search";
import { Annotation, Compartment, EditorSelection, EditorState, Prec } from "@codemirror/state";
import {
  crosshairCursor,
  drawSelection,
  dropCursor,
  EditorView,
  highlightActiveLineGutter,
  highlightSpecialChars,
  keymap,
  lineNumbers,
  placeholder as placeholderText,
  rectangularSelection,
} from "@codemirror/view";
import { accessLint, type AccessLintDeps } from "./access-lint";
import { sqlCompletion, type CompletionDeps } from "./completion-source";
import { signatureHelp } from "./signature-help";
import { runnableIn, sqlLanguage } from "./sql-language";
import { sqlEditorTheme } from "./theme";

// The CodeMirror 6 SQL editor (ADR-033), created imperatively so the
// workbench can load this module - and CodeMirror with it - as its own chunk.
// Undo/redo, multi-cursor (Alt+drag, Mod+D), folding, search (Mod+F) and
// bracket matching come from CodeMirror; SQL knowledge from our lexer,
// statement splitter and suggestion sources.

export type SqlEditorOptions = {
  doc: string;
  placeholder: string;
  /** Accessible name of the editing area. */
  label: string;
  /** Id of the editing area (the hint describes it). */
  id?: string;
  describedBy?: string;
};

export type SqlEditorCallbacks = {
  /** The text changed by an edit in the editor (not by setDoc). */
  onDoc: (text: string) => void;
  /** The cursor moved or the selection changed: main cursor and selected text. */
  onSelection: (cursor: number, selected: string) => void;
  /** Mod+Enter: run this text (selection or statement at the cursor). */
  onRun: (text: string) => void;
  completion: CompletionDeps;
  /** Access cues: tables the caller cannot resolve or use, marked as they type. */
  access?: AccessLintDeps;
};

export type SqlEditorInstance = {
  view: EditorView;
  /** Replaces the text from outside (a tab switch, a restored draft); not reported back. */
  setDoc: (text: string) => void;
  setPlaceholder: (text: string) => void;
  /** Inserts `text` over the selection, as one undoable edit, and focuses. */
  insert: (text: string) => void;
  focus: () => void;
  /** Lints again now (the tab's catalog or schema changed). */
  relint: () => void;
  destroy: () => void;
};

const external = Annotation.define<boolean>();

export function createSqlEditor(parent: HTMLElement, options: SqlEditorOptions, callbacks: SqlEditorCallbacks): SqlEditorInstance {
  const placeholderSlot = new Compartment();
  const runKeys = Prec.highest(
    keymap.of([
      {
        key: "Mod-Enter",
        preventDefault: true,
        run: (view) => {
          closeCompletion(view);
          const text = runnableIn(view.state);
          if (text !== "") callbacks.onRun(text);
          return true;
        },
      },
    ]),
  );

  const state = EditorState.create({
    doc: options.doc,
    extensions: [
      runKeys,
      lineNumbers(),
      foldGutter(),
      highlightActiveLineGutter(),
      highlightSpecialChars(),
      history(),
      drawSelection(),
      dropCursor(),
      EditorState.allowMultipleSelections.of(true),
      rectangularSelection(),
      crosshairCursor(),
      indentOnInput(),
      bracketMatching(),
      highlightSelectionMatches(),
      search({ top: true }),
      sqlLanguage(),
      sqlCompletion(callbacks.completion),
      signatureHelp(),
      callbacks.access ? accessLint(callbacks.access) : [],
      keymap.of([...completionKeymap, ...searchKeymap, ...historyKeymap, ...foldKeymap, ...defaultKeymap]),
      placeholderSlot.of(placeholderText(options.placeholder)),
      sqlEditorTheme,
      EditorView.contentAttributes.of({
        "aria-label": options.label,
        // Focusable for assistive tech and test DOMs that do not treat contenteditable as focusable.
        tabindex: "0",
        ...(options.id ? { id: options.id } : {}),
        ...(options.describedBy ? { "aria-describedby": options.describedBy } : {}),
      }),
      EditorView.updateListener.of((update) => {
        if (update.docChanged && !update.transactions.some((tr) => tr.annotation(external))) callbacks.onDoc(update.state.doc.toString());
        if (update.docChanged || update.selectionSet) {
          const main = update.state.selection.main;
          callbacks.onSelection(main.head, update.state.sliceDoc(main.from, main.to));
        }
      }),
    ],
  });
  const view = new EditorView({ state, parent });

  return {
    view,
    setDoc: (text) => {
      const current = view.state.doc.toString();
      if (text === current) return;
      const head = Math.min(view.state.selection.main.head, text.length);
      view.dispatch({ changes: { from: 0, to: current.length, insert: text }, selection: { anchor: head }, annotations: external.of(true) });
    },
    setPlaceholder: (text) => view.dispatch({ effects: placeholderSlot.reconfigure(placeholderText(text)) }),
    insert: (text) => {
      view.dispatch(view.state.changeByRange((range) => ({ changes: { from: range.from, to: range.to, insert: text }, range: EditorSelection.cursor(range.from + text.length) })), {
        scrollIntoView: true,
        userEvent: "input.paste",
      });
      view.focus();
    },
    focus: () => view.focus(),
    relint: () => forceLinting(view),
    destroy: () => view.destroy(),
  };
}

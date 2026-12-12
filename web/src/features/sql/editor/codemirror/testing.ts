import { EditorView } from "@codemirror/view";
import { act, screen } from "@testing-library/react";

// Test helpers for the CodeMirror SQL editor in jsdom. jsdom has no layout:
// ranges have no client rects, and typing into a contenteditable does not
// reach CodeMirror's DOM observer reliably, so tests type through
// transactions marked as typing (which is what opens completion) and read the
// text from the editor state. Keys (Mod+Enter, Enter, Tab, Escape) go
// through user-event to the focused editing area as in a browser.

const emptyRects = () => Object.assign([], { item: () => null }) as unknown as DOMRectList;
const zeroRect = () => ({ x: 0, y: 0, top: 0, left: 0, right: 0, bottom: 0, width: 0, height: 0, toJSON: () => ({}) }) as DOMRect;
if (typeof Range !== "undefined") {
  Range.prototype.getClientRects ??= emptyRects;
  Range.prototype.getBoundingClientRect ??= zeroRect;
}
if (typeof document !== "undefined") document.elementFromPoint ??= () => null;

const viewOf = (element: HTMLElement): EditorView => {
  const view = EditorView.findFromDOM(element);
  if (!view) throw new Error("not a CodeMirror editor");
  return view;
};

/** The SQL editor once it has loaded (it is a lazy chunk). */
export async function findSqlEditor(): Promise<EditorView> {
  return viewOf(await screen.findByLabelText("SQL"));
}

/** The SQL editor, already loaded. */
export const sqlEditor = (): EditorView => viewOf(screen.getByLabelText("SQL"));

/** The editor's text. */
export const sqlText = (view: EditorView = sqlEditor()): string => view.state.doc.toString();

/** Types `text` at the cursor one character at a time, as typing does, and leaves the editor focused. */
export async function typeSql(text: string, view?: EditorView): Promise<EditorView> {
  const target = view ?? (await findSqlEditor());
  act(() => {
    target.focus();
    for (const char of text) target.dispatch({ ...target.state.replaceSelection(char), userEvent: "input.type", scrollIntoView: true });
  });
  return target;
}

/** Selects `from`..`to` (a cursor when `to` is left out). */
export function selectSql(from: number, to: number = from, view: EditorView = sqlEditor()): void {
  act(() => {
    view.focus();
    view.dispatch({ selection: { anchor: from, head: to } });
  });
}

/** Clears the editor's text. */
export function clearSql(view: EditorView = sqlEditor()): void {
  act(() => view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: "" }, userEvent: "delete" }));
}

/**
 * Waits out CodeMirror's interaction delay: a list opened less than 75 ms
 * ago ignores Enter and Tab, so a fast typist does not accept by accident.
 */
export const afterListOpens = () => new Promise((resolve) => setTimeout(resolve, 100));

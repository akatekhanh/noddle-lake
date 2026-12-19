import { StateEffect, StateField, type EditorState, type Extension } from "@codemirror/state";
import { EditorView, showTooltip, type Tooltip } from "@codemirror/view";
import { aiFunction, callAt, type AiFunction } from "../ai-functions";
import { parsedSql } from "./sql-language";

// Signature help for the AI functions: while the cursor is inside the
// parentheses of ai_query( ... ), vector_search( ... ) and the others, a
// small tooltip above the call shows the signature with the current
// argument marked and one line on what the function does. Only while the
// editor has focus and nothing is selected.

export type SignatureHelp = { fn: AiFunction; arg: number; pos: number };

/** The AI function call around the cursor in `state`, if any. */
export function signatureAt(state: EditorState): SignatureHelp | null {
  const main = state.selection.main;
  if (!main.empty) return null;
  const frame = callAt(parsedSql(state).tokens, main.head);
  if (!frame) return null;
  const fn = aiFunction(frame.name);
  return fn ? { fn, arg: frame.arg, pos: frame.start } : null;
}

/** For vector_search the argument is the one being named, else the position. */
function currentParam(help: SignatureHelp, state: EditorState): number {
  if (!help.fn.table) return Math.min(help.arg, help.fn.params.length - 1);
  const before = state.sliceDoc(help.pos, state.selection.main.head);
  const named = /(\w+)\s*=>[^,]*$/.exec(before)?.[1]?.toLowerCase();
  const index = named ? help.fn.params.findIndex((p) => p.replace(/^\[/, "").startsWith(`${named} `)) : -1;
  return index;
}

function render(help: SignatureHelp, state: EditorState): HTMLElement {
  const box = document.createElement("div");
  box.className = "cm-sql-signature";
  const code = document.createElement("code");
  code.className = "cm-sql-signature-code";
  const current = currentParam(help, state);
  code.append(`${help.fn.name}(`);
  help.fn.params.forEach((param, i) => {
    if (i > 0) code.append(", ");
    if (i === current) {
      const mark = document.createElement("span");
      mark.className = "cm-sql-signature-current";
      mark.textContent = param;
      code.append(mark);
    } else code.append(param);
  });
  code.append(`) -> ${help.fn.returns}`);
  const text = document.createElement("p");
  text.className = "cm-sql-signature-text";
  text.textContent = help.fn.description;
  box.append(code, text);
  return box;
}

const setFocus = StateEffect.define<boolean>();

type HelpState = { focused: boolean; tooltip: Tooltip | null };

function tooltipFor(state: EditorState, focused: boolean): Tooltip | null {
  if (!focused) return null;
  const help = signatureAt(state);
  if (!help) return null;
  return { pos: help.pos, above: true, strictSide: false, arrow: false, create: (view) => ({ dom: render(help, view.state) }) };
}

const helpField = StateField.define<HelpState>({
  create: () => ({ focused: false, tooltip: null }),
  update(value, tr) {
    // Typing or moving the cursor means the editor has focus, even before the focus effect lands.
    let focused = value.focused || tr.isUserEvent("input") || tr.isUserEvent("delete") || tr.isUserEvent("select");
    for (const effect of tr.effects) if (effect.is(setFocus)) focused = effect.value;
    if (!tr.docChanged && !tr.selection && focused === value.focused) return value;
    return { focused, tooltip: tooltipFor(tr.state, focused) };
  },
  provide: (field) => showTooltip.from(field, (value) => value.tooltip),
});

/** Signature help for AI function calls (a tooltip above the call). */
export function signatureHelp(): Extension {
  return [helpField, EditorView.focusChangeEffect.of((_state, focusing) => setFocus.of(focusing))];
}

/** The signature help tooltip state (tests). */
export const signatureTooltip = (state: EditorState): Tooltip | null => state.field(helpField, false)?.tooltip ?? null;

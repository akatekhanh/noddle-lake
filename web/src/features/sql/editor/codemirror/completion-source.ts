import {
  acceptCompletion,
  autocompletion,
  type Completion,
  type CompletionResult,
  type CompletionSource,
} from "@codemirror/autocomplete";
import { EditorState, Prec, type Extension } from "@codemirror/state";
import { keymap } from "@codemirror/view";
import { completionContext, type CompletionContext } from "../completion-context";
import { suggest, type Defaults, type Metadata, type Need, type Suggestion, type SuggestionKind } from "../suggestions";
import { parsedSql } from "./sql-language";

// Our suggestion sources as a CodeMirror completion source: the completion
// context and the catalog (or mart) suggestions decide what is offered and
// in which order; CodeMirror draws the list and handles the keys.

export type CompletionDeps = {
  /** The tab's default catalog and schema, or the mart names on the serving target. */
  defaults: () => Defaults;
  /** Catalog metadata as far as it is loaded now. */
  metadata: () => Metadata;
  /** Loads listings a suggestion needs; resolves once they are in (or failed). */
  load: (needs: Need[]) => Promise<void>;
  /** Icon for a kind of suggestion (a fresh node per call). */
  icon?: (kind: SuggestionKind) => Node | null;
};

/** A typed character that may start or continue a name. */
const NAME_CHAR = /[A-Za-z0-9_.$"]/;

/** Opens on a typed name character or dot; a bare word needs two letters outside a FROM clause. */
export function worthOpening(context: CompletionContext): boolean {
  if (context.qualifiers.length > 0) return true;
  if (context.clause === "table") return true;
  return context.partial.length >= 2;
}

const toOption = (item: Suggestion): Completion => ({ label: item.label, apply: item.insert, type: item.kind, detail: item.detail });

export function sqlCompletionSource(deps: CompletionDeps): CompletionSource {
  return async (cx): Promise<CompletionResult | null> => {
    const text = cx.state.doc.toString();
    if (!cx.explicit && !NAME_CHAR.test(text[cx.pos - 1] ?? "")) return null;
    const context = completionContext(text, cx.pos, parsedSql(cx.state).tokens);
    if (!context || (!cx.explicit && !worthOpening(context))) return null;
    let result = suggest(context, deps.metadata(), deps.defaults());
    if (result.needs.length > 0) {
      await deps.load(result.needs);
      if (cx.aborted) return null;
      result = suggest(context, deps.metadata(), deps.defaults());
    }
    if (result.items.length === 0) return null;
    // Our ranking is final: no refiltering, the list keeps its order.
    return { from: context.from, to: cx.pos, filter: false, options: result.items.map(toOption) };
  };
}

/** Autocompletion with our source, the kit's icons, and Tab accepting like Enter. */
export function sqlCompletion(deps: CompletionDeps): Extension {
  return [
    autocompletion({
      override: [sqlCompletionSource(deps)],
      icons: false,
      maxRenderedOptions: 50,
      addToOptions: [
        {
          position: 20,
          render: (completion) => {
            const span = document.createElement("span");
            span.className = "cm-sql-completion-icon";
            span.setAttribute("aria-hidden", "true");
            const icon = deps.icon?.(completion.type as SuggestionKind);
            if (icon) span.appendChild(icon);
            return span;
          },
        },
        {
          position: 90,
          render: (completion) => {
            const span = document.createElement("span");
            span.className = "sr-only";
            span.textContent = completion.type ?? "";
            return span;
          },
        },
      ],
    }),
    EditorState.phrases.of({ Completions: "Suggestions" }),
    Prec.highest(keymap.of([{ key: "Tab", run: acceptCompletion }])),
  ];
}

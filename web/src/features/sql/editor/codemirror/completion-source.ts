import {
  acceptCompletion,
  autocompletion,
  type Completion,
  type CompletionResult,
  type CompletionSource,
} from "@codemirror/autocomplete";
import { EditorState, Prec, type Extension } from "@codemirror/state";
import { keymap } from "@codemirror/view";
import { vectorSearchArgsAt } from "../ai-functions";
import { completionContext, type CompletionContext } from "../completion-context";
import { suggest, type Defaults, type Metadata, type Need, type Suggestion, type SuggestionInfo, type SuggestionKind } from "../suggestions";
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
  /** Icon for a kind of suggestion, or the lock of a locked table (a fresh node per call). */
  icon?: (kind: SuggestionKind | "locked") => Node | null;
};

/** A typed character that may start or continue a name. */
const NAME_CHAR = /[A-Za-z0-9_.$"]/;
/** Inside vector_search( ... ): an argument starts after "(", "," or a space too. */
const ARG_CHAR = /[A-Za-z0-9_(,\s]/;

/** Opens on a typed name character or dot; a bare word needs two letters outside a FROM clause or MEASURE( ). */
export function worthOpening(context: CompletionContext): boolean {
  if (context.qualifiers.length > 0) return true;
  if (context.measure) return true;
  if (context.clause === "table") return true;
  return context.partial.length >= 2;
}

/** A completion option; `locked` marks a table the caller may not read. */
type Option = Completion & { locked?: boolean };

/** Signature help beside a function suggestion: the signature, then what it does. */
export function infoNode(info: SuggestionInfo): HTMLElement {
  const box = document.createElement("div");
  box.className = "cm-sql-signature";
  const signature = document.createElement("code");
  signature.className = "cm-sql-signature-code";
  signature.textContent = info.signature;
  const description = document.createElement("p");
  description.className = "cm-sql-signature-text";
  description.textContent = info.description;
  box.append(signature, description);
  return box;
}

/**
 * What a screen reader hears after an option's label and detail: its kind,
 * and "no SELECT" for a locked table - each only when the visible detail does
 * not say it already ("ai_gen AI function", not "ai_gen AI function function").
 */
export function spokenSuffix(completion: Pick<Option, "type" | "detail" | "locked">): string {
  const detail = (completion.detail ?? "").toLowerCase();
  const said = new Set(detail.split(/[^a-z_]+/).filter(Boolean));
  const parts: string[] = [];
  if (completion.type && !said.has(completion.type.toLowerCase())) parts.push(completion.type);
  if (completion.locked && !detail.includes("no select")) parts.push("no SELECT");
  return parts.join(", ");
}

const toOption = (item: Suggestion): Option => ({
  label: item.label,
  apply: item.insert,
  type: item.kind,
  detail: item.detail,
  ...(item.locked ? { locked: true } : {}),
  ...(item.info ? { info: () => infoNode(item.info!) } : {}),
});

export function sqlCompletionSource(deps: CompletionDeps): CompletionSource {
  return async (cx): Promise<CompletionResult | null> => {
    const text = cx.state.doc.toString();
    const { tokens } = parsedSql(cx.state);
    // Named arguments of vector_search( ... ) at an argument's start; nothing else fits there.
    const args = vectorSearchArgsAt(text, tokens, cx.pos);
    if (args) {
      if ((!cx.explicit && !ARG_CHAR.test(text[cx.pos - 1] ?? "")) || args.items.length === 0) return null;
      const options = args.items.map((a) => toOption({ label: a.label, insert: a.insert, kind: "argument", detail: a.detail }));
      return { from: args.from, to: cx.pos, filter: false, options };
    }
    // A typed "(" opens the list only for MEASURE( - a metric view's measures.
    const typed = text[cx.pos - 1] ?? "";
    if (!cx.explicit && !NAME_CHAR.test(typed) && typed !== "(") return null;
    const context = completionContext(text, cx.pos, tokens);
    if (!context || (!cx.explicit && !worthOpening(context))) return null;
    if (!cx.explicit && typed === "(" && !context.measure) return null;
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
      optionClass: (completion) => ((completion as Option).locked ? "cm-completionOption-locked" : ""),
      addToOptions: [
        {
          position: 60,
          render: (completion) => {
            if (!(completion as Option).locked) return null;
            const span = document.createElement("span");
            span.className = "cm-sql-completion-lock";
            span.title = "Browse only - metadata visible, no SELECT";
            const icon = deps.icon?.("locked");
            if (icon) span.appendChild(icon);
            return span;
          },
        },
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
            const text = spokenSuffix(completion as Option);
            if (!text) return null;
            const span = document.createElement("span");
            span.className = "sr-only";
            span.textContent = text;
            return span;
          },
        },
      ],
    }),
    EditorState.phrases.of({ Completions: "Suggestions" }),
    Prec.highest(keymap.of([{ key: "Tab", run: acceptCompletion }])),
  ];
}

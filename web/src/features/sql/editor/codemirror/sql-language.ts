import { PostgreSQL } from "@codemirror/lang-sql";
import { foldService, LanguageSupport } from "@codemirror/language";
import { RangeSet, RangeSetBuilder, StateField, type EditorState } from "@codemirror/state";
import { Decoration, GutterMarker, gutterLineClass, ViewPlugin, type DecorationSet, type EditorView, type ViewUpdate } from "@codemirror/view";
import { tokenize, type Token, type TokenType } from "../sql-lexer";
import { runnableText, splitStatements, statementAt, type Statement } from "../statements";

// SQL language support for CodeMirror built on our own lexer and statement
// splitter: they colour the text, find the statement at the cursor (for Run
// and the gutter rule) and fold multi-line statements. The lang-sql parser
// (PostgreSQL dialect, closest to DuckDB) only adds what needs a syntax
// tree - indentation, comment toggling and bracket context; its token
// styles are not used.

type Parsed = { tokens: Token[]; statements: Statement[] };

function parse(text: string): Parsed {
  const tokens = tokenize(text);
  return { tokens, statements: splitStatements(text, tokens) };
}

/** Tokens and statements of the document, recomputed once per change. */
export const parsedField = StateField.define<Parsed>({
  create: (state) => parse(state.doc.toString()),
  update: (value, tr) => (tr.docChanged ? parse(tr.state.doc.toString()) : value),
});

export const parsedSql = (state: EditorState): Parsed => state.field(parsedField);

/** What Run and Cmd/Ctrl+Enter run in `state`: the main selection, else the statement at the cursor. */
export function runnableIn(state: EditorState): string {
  const main = state.selection.main;
  return runnableText(parsedSql(state).statements, main.head, state.sliceDoc(main.from, main.to));
}

// Colours come from ui.palette only (P-UI-01): keywords accent, literals and
// functions accent-strong, comments and operators muted, names ink. Colour
// only - weight and style would shift the monospace columns.
const CLASS: Record<TokenType, string> = {
  keyword: "text-accent",
  function: "text-accent-strong",
  string: "text-accent-strong",
  number: "text-accent-strong",
  param: "text-accent",
  comment: "text-muted",
  operator: "text-muted",
  punct: "text-muted",
  ident: "text-ink",
  quoted: "text-ink",
  space: "",
};

const MARKS = Object.fromEntries(
  Object.entries(CLASS).map(([type, className]) => [type, className ? Decoration.mark({ class: className }) : null]),
) as Record<TokenType, Decoration | null>;

/** Index of the first token ending after `pos` (tokens are sorted and contiguous). */
function firstTokenAfter(tokens: Token[], pos: number): number {
  let low = 0;
  let high = tokens.length;
  while (low < high) {
    const mid = (low + high) >> 1;
    if (tokens[mid]!.end <= pos) low = mid + 1;
    else high = mid;
  }
  return low;
}

function highlights(view: EditorView): DecorationSet {
  const { tokens } = parsedSql(view.state);
  const builder = new RangeSetBuilder<Decoration>();
  for (const { from, to } of view.visibleRanges) {
    for (let i = firstTokenAfter(tokens, from); i < tokens.length && tokens[i]!.start < to; i += 1) {
      const token = tokens[i]!;
      const mark = MARKS[token.type];
      if (mark) builder.add(Math.max(token.start, from), Math.min(token.end, to), mark);
    }
  }
  return builder.finish();
}

/** Colours the visible tokens. */
const highlighter = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;
    constructor(view: EditorView) {
      this.decorations = highlights(view);
    }
    update(update: ViewUpdate) {
      if (update.docChanged || update.viewportChanged) this.decorations = highlights(update.view);
    }
  },
  { decorations: (plugin) => plugin.decorations },
);

class StatementLine extends GutterMarker {
  elementClass = "cm-sql-statement-line";
}
const statementLine = new StatementLine();

/** With several statements, the gutter marks the lines of the one Run would run. */
const statementGutter = gutterLineClass.compute([parsedField, "selection"], (state) => {
  const { statements } = parsedSql(state);
  if (statements.length < 2) return RangeSet.empty;
  const current = statementAt(statements, state.selection.main.head);
  if (!current) return RangeSet.empty;
  const builder = new RangeSetBuilder<GutterMarker>();
  const last = state.doc.lineAt(current.end).number;
  for (let n = state.doc.lineAt(current.start).number; n <= last; n += 1) {
    const line = state.doc.line(n);
    builder.add(line.from, line.from, statementLine);
  }
  return builder.finish();
});

/** A statement spanning several lines folds from the end of its first line. */
const statementFolding = foldService.of((state, lineStart, lineEnd) => {
  const statement = parsedSql(state).statements.find((s) => s.start >= lineStart && s.start <= lineEnd);
  return statement && statement.end > lineEnd ? { from: lineEnd, to: statement.end } : null;
});

/** The SQL language: lang-sql's parser plus our highlighting, statement gutter and folding. */
export function sqlLanguage(): LanguageSupport {
  return new LanguageSupport(PostgreSQL.language, [parsedField, highlighter, statementGutter, statementFolding]);
}

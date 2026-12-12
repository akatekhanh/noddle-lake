import { tokenize, type Token } from "./sql-lexer";

// Statement splitting on top-level semicolons (never inside strings, quoted
// names or comments) and "the statement at the cursor" for Run.

export type Statement = {
  /** Offsets in the editor text, the trailing ";" excluded. */
  start: number;
  end: number;
  /** Text without surrounding whitespace and the terminator. */
  text: string;
};

/** Statements of `text` with something other than space and comments in them. */
export function splitStatements(text: string, tokens: Token[] = tokenize(text)): Statement[] {
  const statements: Statement[] = [];
  let start = 0;
  let meaningful = false;
  const close = (end: number) => {
    if (meaningful) {
      const raw = text.slice(start, end);
      const lead = raw.length - raw.trimStart().length;
      const body = raw.trim();
      statements.push({ start: start + lead, end: start + lead + body.length, text: body });
    }
    meaningful = false;
  };
  for (const token of tokens) {
    if (token.type === "punct" && token.text === ";") {
      close(token.start);
      start = token.end;
    } else if (token.type !== "space" && token.type !== "comment") {
      meaningful = true;
    }
  }
  close(text.length);
  return statements;
}

/**
 * The statement the cursor is in. On the blank space between two
 * statements it is the one before (just typed "...;" and pressed run),
 * before the first it is the first.
 */
export function statementAt(statements: Statement[], cursor: number): Statement | null {
  if (statements.length === 0) return null;
  let found = statements[0]!;
  for (const statement of statements) {
    if (statement.start <= cursor) found = statement;
    else break;
  }
  return found;
}

/** Line (0-based) of each offset boundary, for marking the current statement's lines. */
export function lineSpan(text: string, statement: Statement): { first: number; last: number } {
  const first = text.slice(0, statement.start).split("\n").length - 1;
  const last = first + text.slice(statement.start, statement.end).split("\n").length - 1;
  return { first, last };
}

/**
 * What Run and Cmd/Ctrl+Enter run: the selection when there is one, else
 * the statement at the cursor (the only statement when there is one).
 */
export function runnableText(statements: Statement[], cursor: number, selection: string): string {
  if (selection.trim()) return selection.trim();
  if (statements.length <= 1) return statements[0]?.text ?? "";
  return statementAt(statements, cursor)?.text ?? "";
}

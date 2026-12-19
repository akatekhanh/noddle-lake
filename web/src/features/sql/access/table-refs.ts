import { tokenize, unquote, type Token } from "../editor/sql-lexer";

// The tables a SQL text names, with where each name sits, for the access
// linter and for explaining a refused statement. Pure and lenient, like the
// lexer: it reads FROM / JOIN lists, INSERT / MERGE INTO, UPDATE, DELETE
// FROM, INSERT OVERWRITE TABLE and MERGE ... USING, and skips what is not a
// catalog table - subqueries, table functions (read_csv(...)), file
// strings, and names a WITH clause defines. A name it cannot read is left
// out (no cue) rather than guessed.

export type TableReference = {
  /** Unquoted name parts as written: [table], [schema, table] or [catalog, schema, table]. */
  parts: string[];
  /** Offsets of the whole dotted name in the text. */
  from: number;
  to: number;
  /** Written to (INSERT / UPDATE / DELETE / MERGE target): needs MODIFY; else read: needs SELECT. */
  write: boolean;
};

const significant = (token: Token) => token.type !== "space" && token.type !== "comment";
const word = (token: Token | undefined) => (token && token.type === "keyword" ? token.text.toUpperCase() : "");
const isName = (token: Token | undefined) => !!token && (token.type === "ident" || token.type === "quoted");

/** Index just after the group opening at `open` ("(" ... matching ")"). */
function skipGroup(list: Token[], open: number): number {
  let depth = 0;
  for (let i = open; i < list.length; i += 1) {
    const text = list[i]!.text;
    if (text === "(") depth += 1;
    else if (text === ")") {
      depth -= 1;
      if (depth === 0) return i + 1;
    }
  }
  return list.length;
}

/**
 * A dotted name starting at `at`: up to three parts; a keyword is a part
 * only when a dot follows it (`system.access.audit`). Null when there is
 * none, when it is a function call, or when it has more than three parts.
 */
function readName(list: Token[], at: number): { parts: string[]; from: number; to: number; next: number } | null {
  const parts: string[] = [];
  let i = at;
  let from = -1;
  let to = -1;
  for (;;) {
    const token = list[i];
    const dotted = list[i + 1]?.text === ".";
    const part = isName(token) || (token?.type === "keyword" && (dotted || parts.length > 0)) || (token?.type === "function" && parts.length > 0);
    if (!token || !part) break;
    if (from < 0) from = token.start;
    to = token.end;
    parts.push(token.type === "quoted" ? unquote(token.text) : token.text);
    if (!dotted) {
      i += 1;
      break;
    }
    i += 2;
  }
  if (parts.length === 0 || parts.length > 3) return null;
  // A table function: read_parquet(...), range(10), unnest(...).
  if (list[i]?.text === "(") return null;
  return { parts, from, to, next: i };
}

/** Index after an optional alias (`AS x`, `x`) following a table name. */
function skipAlias(list: Token[], at: number): number {
  let i = at;
  if (word(list[i]) === "AS") i += 1;
  if (isName(list[i])) i += 1;
  // Column aliases: t(a, b).
  if (list[i]?.text === "(" && i > at) i = skipGroup(list, i);
  return i;
}

/** Names a statement's WITH clauses define (lower-cased), at any depth. */
function cteNames(list: Token[]): Set<string> {
  const names = new Set<string>();
  for (let i = 0; i < list.length; i += 1) {
    const before = list[i - 1];
    const starts = word(before) === "WITH" || word(before) === "RECURSIVE" || before?.text === ",";
    if (!starts || !isName(list[i])) continue;
    let j = i + 1;
    if (list[j]?.text === "(") j = skipGroup(list, j);
    if (word(list[j]) === "AS" && (list[j + 1]?.text === "(" || word(list[j + 1]) === "MATERIALIZED" || word(list[j + 1]) === "NOT")) {
      const token = list[i]!;
      names.add((token.type === "quoted" ? unquote(token.text) : token.text).toLowerCase());
    }
  }
  return names;
}

/** Table references of one statement's significant tokens. */
function statementRefs(list: Token[]): TableReference[] {
  const refs: TableReference[] = [];
  const ctes = cteNames(list);
  const push = (name: { parts: string[]; from: number; to: number }, write: boolean) => {
    if (name.parts.length === 1 && ctes.has(name.parts[0]!.toLowerCase())) return;
    refs.push({ parts: name.parts, from: name.from, to: name.to, write });
  };
  /** A list of names or subqueries separated by commas (FROM a, (select ...) b, c), from `at`. */
  const readList = (at: number, write: boolean) => {
    let j = at;
    for (;;) {
      if (list[j]?.text === "(") {
        j = skipAlias(list, skipGroup(list, j));
      } else {
        const name = readName(list, j);
        if (!name) return;
        push(name, write);
        j = skipAlias(list, name.next);
      }
      if (list[j]?.text !== "," || write) return;
      j += 1;
    }
  };
  for (let i = 0; i < list.length; i += 1) {
    const keyword = word(list[i]);
    const upper = list[i]!.text.toUpperCase();
    if (keyword === "FROM") {
      readList(i + 1, word(list[i - 1]) === "DELETE");
    } else if (keyword === "JOIN") {
      readList(i + 1, false);
    } else if (keyword === "USING" && list[i + 1]?.text !== "(") {
      // MERGE INTO t USING s (JOIN ... USING (cols) names columns).
      const name = readName(list, i + 1);
      if (name) push(name, false);
    } else if (keyword === "INTO" || keyword === "UPDATE" || (keyword === "TABLE" && list[i - 1]?.text.toUpperCase() === "OVERWRITE")) {
      // INSERT INTO t, MERGE INTO t, UPDATE t, INSERT OVERWRITE TABLE t.
      const name = readName(list, i + 1);
      if (name) push(name, true);
    } else if (upper === "OVERWRITE" && word(list[i + 1]) !== "TABLE") {
      const name = readName(list, i + 1);
      if (name) push(name, true);
    }
  }
  // Text order (a subquery's tables are found after the FROM list that holds it).
  refs.sort((a, b) => a.from - b.from);
  return refs;
}

/** Every table reference in `text`, statement by statement, in text order. */
export function tableReferences(text: string, tokens: Token[] = tokenize(text)): TableReference[] {
  const list = tokens.filter(significant);
  const refs: TableReference[] = [];
  let start = 0;
  for (let i = 0; i <= list.length; i += 1) {
    if (i === list.length || (list[i]!.type === "punct" && list[i]!.text === ";")) {
      refs.push(...statementRefs(list.slice(start, i)));
      start = i + 1;
    }
  }
  return refs;
}

/** The tab's context for resolving short names. */
export type NameContext = { catalog: string; schema: string };

/**
 * The three-part full name a reference means in the tab's context, lower-cased
 * as the catalog stores names; null when it cannot be told (a short name
 * without a default catalog or schema) or names no catalog table
 * (information_schema views, which the engine serves itself).
 */
export function fullNameOf(parts: string[], context: NameContext): string | null {
  let three: string[] | null = null;
  if (parts.length === 3) three = parts;
  else if (parts.length === 2 && context.catalog) three = [context.catalog, ...parts];
  else if (parts.length === 1 && context.catalog && context.schema) three = [context.catalog, context.schema, parts[0]!];
  if (!three) return null;
  const lower = three.map((p) => p.toLowerCase());
  if (lower[1] === "information_schema" || lower[1] === "pg_catalog") return null;
  return lower.join(".");
}

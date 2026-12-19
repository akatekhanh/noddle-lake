import { tokenize, unquote, type Token } from "./sql-lexer";

// Where the cursor is, for completion: the dotted name being typed (its
// qualifiers and the partial last part), the clause it sits in, and the
// tables the statement already reads (with their aliases). Pure, for tests.

export type Clause = "table" | "column" | "any";

export type TableRef = { parts: string[]; alias: string | null };

export type CompletionContext = {
  /** Unquoted qualifiers before the last dot: `demo.sales.or` -> [demo, sales]. */
  qualifiers: string[];
  /** The partial name at the cursor (unquoted), possibly empty. */
  partial: string;
  /** Offset where the partial starts; accepting a suggestion replaces from here to the cursor. */
  from: number;
  clause: Clause;
  /** Tables named after FROM / JOIN in the statement around the cursor. */
  tables: TableRef[];
  /** The name is the argument of MEASURE( ... ): a metric view's measure. */
  measure: boolean;
};

const NAME_TYPES = new Set(["ident", "quoted", "keyword", "function"]);
const TABLE_WORDS = new Set(["FROM", "JOIN", "INTO", "TABLE", "UPDATE", "DESCRIBE"]);
const COLUMN_WORDS = new Set(["SELECT", "WHERE", "ON", "BY", "HAVING", "AND", "OR", "NOT", "WHEN", "THEN", "ELSE", "QUALIFY", "SET", "USING"]);
const CLAUSE_END = new Set(["WHERE", "GROUP", "ORDER", "LIMIT", "HAVING", "QUALIFY", "WINDOW", "UNION", "EXCEPT", "INTERSECT", "ON", "USING", "SELECT"]);

const significant = (token: Token) => token.type !== "space" && token.type !== "comment";
const nameOf = (token: Token) => (token.type === "quoted" ? unquote(token.text) : token.text);

/** Bounds of the statement holding `cursor`: between the semicolons around it. */
function statementTokens(tokens: Token[], cursor: number): Token[] {
  let first = 0;
  let last = tokens.length;
  for (let i = 0; i < tokens.length; i += 1) {
    const token = tokens[i]!;
    if (token.type !== "punct" || token.text !== ";") continue;
    if (token.end <= cursor) first = i + 1;
    else {
      last = i;
      break;
    }
  }
  return tokens.slice(first, last);
}

/** Tables after FROM / JOIN (and commas in a FROM list), with an optional alias. */
export function tableRefs(tokens: Token[]): TableRef[] {
  const list = tokens.filter(significant);
  const refs: TableRef[] = [];
  for (let i = 0; i < list.length; i += 1) {
    const word = list[i]!.text.toUpperCase();
    if (word !== "FROM" && word !== "JOIN") continue;
    let j = i + 1;
    for (;;) {
      const parts: string[] = [];
      while (list[j] && NAME_TYPES.has(list[j]!.type) && !(list[j]!.type === "keyword" && parts.length === 0 && CLAUSE_END.has(list[j]!.text.toUpperCase()))) {
        parts.push(nameOf(list[j]!));
        if (list[j + 1]?.text !== ".") break;
        j += 2;
      }
      if (parts.length === 0) break;
      j += 1;
      let alias: string | null = null;
      if (list[j]?.text.toUpperCase() === "AS") j += 1;
      const candidate = list[j];
      if (candidate && (candidate.type === "ident" || candidate.type === "quoted")) {
        alias = nameOf(candidate);
        j += 1;
      }
      refs.push({ parts, alias });
      if (list[j]?.text !== ",") break;
      j += 1;
    }
  }
  return refs;
}

/** The completion context at `cursor`, or null inside a string, comment or number. */
export function completionContext(text: string, cursor: number, tokens: Token[] = tokenize(text)): CompletionContext | null {
  const inside = tokens.find((t) => t.start < cursor && cursor <= t.end && t.type !== "space");
  if (inside && (inside.type === "string" || inside.type === "comment" || inside.type === "number" || inside.type === "param")) {
    // A comment ends at the line break; the cursor right after "--x" is still in it.
    return null;
  }
  const statement = statementTokens(tokens, cursor);
  const before = statement.filter((t) => t.end <= cursor && significant(t));

  let index = before.length - 1;
  let partial = "";
  let from = cursor;
  const last = before[index];
  if (last && NAME_TYPES.has(last.type) && last.end === cursor) {
    partial = nameOf(last);
    from = last.start;
    index -= 1;
  }
  const qualifiers: string[] = [];
  let chainStart = from;
  while (before[index]?.text === "." && before[index - 1] && NAME_TYPES.has(before[index - 1]!.type) && qualifiers.length < 3) {
    qualifiers.unshift(nameOf(before[index - 1]!));
    chainStart = before[index - 1]!.start;
    index -= 2;
  }
  if (before[index]?.text === "." && qualifiers.length === 0) chainStart = before[index]!.start;
  // A dot after something that is not a name ("1.", ").") starts nothing to complete.
  if (qualifiers.length === 0 && partial === "" && last?.text === ".") return null;

  // MEASURE( <name>: only a metric view's measures fit here.
  const measure = before[index]?.text === "(" && (before[index - 1]?.text.toUpperCase() ?? "") === "MEASURE" && before[index - 1]?.type !== "quoted";

  let clause: Clause = "any";
  for (let i = index; i >= 0; i -= 1) {
    const word = before[i]!.type === "keyword" ? before[i]!.text.toUpperCase() : "";
    if (TABLE_WORDS.has(word)) {
      clause = "table";
      break;
    }
    if (COLUMN_WORDS.has(word)) {
      clause = "column";
      break;
    }
  }
  // The name being typed is not a table the statement reads yet.
  const rest = statement.filter((t) => t.end <= chainStart || t.start >= cursor);
  return { qualifiers, partial, from, clause, tables: tableRefs(rest), measure };
}

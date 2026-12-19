import type { Token } from "./sql-lexer";

// The SQL AI functions (business-spec ai.ai_functions): their signatures
// for completion and signature help, the named arguments of vector_search,
// and the helpers that find calls in a statement (for the cost badge) and
// the call around the cursor (for signature help and argument completion).
// Pure, for tests.

export type AiFunction = {
  name: string;
  /** Parameters as shown: "name TYPE", optional ones with a default or in brackets. */
  params: string[];
  returns: string;
  /** One line: what it does. */
  description: string;
  /** vector_search: a table function, named arguments only. */
  table?: boolean;
};

export const AI_FUNCTIONS: AiFunction[] = [
  {
    name: "ai_query",
    params: ["endpoint VARCHAR", "prompt VARCHAR", "[options VARCHAR]"],
    returns: "VARCHAR",
    description:
      "Calls the named serving endpoint once per row. options is a constant JSON string: fail_on_error, response_format, max_tokens, temperature, max_rows.",
  },
  { name: "ai_gen", params: ["prompt VARCHAR"], returns: "VARCHAR", description: "Answers the prompt with the workspace's default chat endpoint." },
  {
    name: "ai_classify",
    params: ["text VARCHAR", "labels VARCHAR[]"],
    returns: "VARCHAR",
    description: "One of the labels (['bug', 'feature'] or 'bug,feature'), or NULL when none fits.",
  },
  { name: "ai_extract", params: ["text VARCHAR", "labels VARCHAR[]"], returns: "VARCHAR", description: "A JSON object {label: value or null} for each label." },
  { name: "ai_summarize", params: ["text VARCHAR", "[max_words INTEGER = 50]"], returns: "VARCHAR", description: "A summary of at most max_words words." },
  { name: "ai_translate", params: ["text VARCHAR", "to_lang VARCHAR"], returns: "VARCHAR", description: "The text in the target language ('es', 'French' ...)." },
  { name: "ai_mask", params: ["text VARCHAR", "labels VARCHAR[]"], returns: "VARCHAR", description: "The text with each entity of those kinds replaced by [MASKED]." },
  { name: "ai_similarity", params: ["a VARCHAR", "b VARCHAR"], returns: "DOUBLE", description: "Cosine similarity of the two texts' embeddings, from -1 to 1." },
  { name: "ai_analyze_sentiment", params: ["text VARCHAR"], returns: "VARCHAR", description: "positive, negative, neutral or mixed." },
  { name: "ai_fix_grammar", params: ["text VARCHAR"], returns: "VARCHAR", description: "The text with grammar and spelling corrected." },
  {
    name: "vector_search",
    params: ["index => VARCHAR", "query_text => VARCHAR", "[num_results => INTEGER = 10]", "[query_type => 'ANN' | 'HYBRID']", "[filters => VARCHAR]"],
    returns: "TABLE (the index's key and text columns, score DOUBLE)",
    description: "Rows of a vector index closest to the query, read as you (needs SELECT on the index). Arguments are constants.",
    table: true,
  },
];

const BY_NAME = new Map(AI_FUNCTIONS.map((f) => [f.name, f]));

/** The AI function named `name` (any case), if it is one. */
export function aiFunction(name: string): AiFunction | undefined {
  return BY_NAME.get(name.toLowerCase());
}

/** "ai_gen(prompt VARCHAR) -> VARCHAR". */
export function signatureOf(fn: AiFunction): string {
  return `${fn.name}(${fn.params.join(", ")}) -> ${fn.returns}`;
}

export type NamedArg = { name: string; hint: string };

/** vector_search's named arguments, in the order they are usually written. */
export const VECTOR_SEARCH_ARGS: NamedArg[] = [
  { name: "index", hint: "'catalog.schema.index'" },
  { name: "query_text", hint: "text to search for" },
  { name: "num_results", hint: "INTEGER, default 10" },
  { name: "query_type", hint: "'ANN' or 'HYBRID'" },
  { name: "filters", hint: `'{"col": "value"}'` },
];

const significant = (token: Token) => token.type !== "space" && token.type !== "comment";

/**
 * AI functions a statement calls, lower case, in order of first use. Only
 * real calls count: the lexer marks a known function followed by "(" as a
 * function token, never inside a string or comment, never after a dot.
 */
export function aiCallsIn(tokens: Token[]): string[] {
  const found: string[] = [];
  for (const token of tokens) {
    if (token.type !== "function") continue;
    const name = token.text.toLowerCase();
    if (BY_NAME.has(name) && !found.includes(name)) found.push(name);
  }
  return found;
}

export type CallFrame = {
  /** The function's name as typed (lower case), or "" for a bare parenthesis. */
  name: string;
  /** Offset of the function name (or of "(" for a bare group). */
  start: number;
  /** 0-based argument the cursor is in. */
  arg: number;
  /** Named arguments already given ("name =>"), lower case. */
  named: string[];
  /** The last significant token before the cursor opens an argument ("(" or ","). */
  atArgStart: boolean;
};

/**
 * The innermost call whose parentheses hold `cursor`, from the tokens of
 * the text; null outside any parentheses. A partial name being typed at the
 * cursor does not count as the argument's start.
 */
export function callAt(tokens: Token[], cursor: number): CallFrame | null {
  const stack: CallFrame[] = [];
  let previous: Token | undefined;
  let last: Token | undefined;
  for (const token of tokens) {
    // A token reaching past the cursor (a partial name, a string being typed) ends the scan.
    if (token.end > cursor) break;
    if (!significant(token)) continue;
    if (token.type === "punct" && token.text === "(") {
      const callee = previous && (previous.type === "function" || previous.type === "ident" || previous.type === "keyword") ? previous : undefined;
      stack.push({ name: callee?.text.toLowerCase() ?? "", start: callee?.start ?? token.start, arg: 0, named: [], atArgStart: true });
    } else if (token.type === "punct" && token.text === ")") {
      stack.pop();
    } else if (token.type === "punct" && token.text === ",") {
      const top = stack.at(-1);
      if (top) top.arg += 1;
    } else if (token.type === "operator" && token.text === "=>") {
      const top = stack.at(-1);
      if (top && previous && previous.type !== "string") top.named.push(previous.text.toLowerCase());
    }
    previous = token;
    last = token;
  }
  const top = stack.at(-1);
  if (!top) return null;
  return { ...top, atArgStart: last?.text === "(" || last?.text === "," };
}

/** The partial name ending at `cursor` (letters, digits, _), possibly "". */
function partialAt(text: string, cursor: number): { word: string; from: number } {
  let from = cursor;
  while (from > 0 && /[A-Za-z0-9_]/.test(text[from - 1]!)) from -= 1;
  return { word: text.slice(from, cursor), from };
}

export type ArgSuggestion = { label: string; insert: string; detail: string };

/**
 * Named-argument suggestions inside vector_search( ... ): at an argument's
 * start, the arguments not given yet, filtered by the partial name typed.
 * Null when the cursor is not at such a place (inside a string, after a
 * value, in another call).
 */
export function vectorSearchArgsAt(text: string, tokens: Token[], cursor: number): { from: number; items: ArgSuggestion[] } | null {
  const inside = tokens.find((t) => t.start < cursor && cursor <= t.end);
  if (inside && (inside.type === "string" || inside.type === "comment" || inside.type === "quoted" || inside.type === "number")) return null;
  const { word, from } = partialAt(text, cursor);
  const frame = callAt(tokens, from);
  if (!frame || frame.name !== "vector_search" || !frame.atArgStart) return null;
  const needle = word.toLowerCase();
  const items = VECTOR_SEARCH_ARGS.filter((a) => !frame.named.includes(a.name) && a.name.startsWith(needle)).map((a) => ({
    label: `${a.name} =>`,
    insert: `${a.name} => `,
    detail: a.hint,
  }));
  return { from, items };
}

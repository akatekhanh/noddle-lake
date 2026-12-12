import { FUNCTIONS, KEYWORDS, RESERVED } from "./sql-keywords";

// A small SQL tokenizer for highlighting, statement splitting and
// completion. It never fails: anything it does not recognise is one
// "punct" character, and an unterminated string or comment runs to the end.

export type TokenType = "keyword" | "function" | "ident" | "quoted" | "string" | "number" | "comment" | "operator" | "punct" | "space" | "param";

export type Token = { type: TokenType; start: number; end: number; text: string };

const IDENT_START = /[A-Za-z_À-￿]/;
const IDENT_PART = /[A-Za-z0-9_$À-￿]/;
const OPERATORS = ["::", "<=", ">=", "<>", "!=", "||", "->>", "->", "=>", "**", "//"];
const OPERATOR_CHARS = new Set(["=", "<", ">", "+", "-", "*", "/", "%", "!", "|", "&", "^", "~", ":"]);

/** End of a quoted run starting at `start` with `quote`; a doubled quote is an escaped one. */
function quotedEnd(text: string, start: number, quote: string): number {
  let i = start + 1;
  while (i < text.length) {
    if (text[i] === quote) {
      if (text[i + 1] === quote) {
        i += 2;
        continue;
      }
      return i + 1;
    }
    if (quote === "'" && text[i] === "\\" && i + 1 < text.length) {
      i += 2;
      continue;
    }
    i += 1;
  }
  return text.length;
}

function nextNonSpace(text: string, from: number): string {
  for (let i = from; i < text.length; i += 1) if (!/\s/.test(text[i]!)) return text[i]!;
  return "";
}

export function tokenize(text: string): Token[] {
  const tokens: Token[] = [];
  let i = 0;
  // Last token that is not space or a comment (a word after "." is a name, never a keyword).
  let significant: Token | undefined;
  const push = (type: TokenType, end: number) => {
    const token = { type, start: i, end, text: text.slice(i, end) };
    tokens.push(token);
    if (type !== "space" && type !== "comment") significant = token;
    i = end;
  };
  while (i < text.length) {
    const c = text[i]!;
    const next = text[i + 1] ?? "";
    if (/\s/.test(c)) {
      let end = i + 1;
      while (end < text.length && /\s/.test(text[end]!)) end += 1;
      push("space", end);
    } else if (c === "-" && next === "-") {
      const end = text.indexOf("\n", i);
      push("comment", end === -1 ? text.length : end);
    } else if (c === "/" && next === "*") {
      const end = text.indexOf("*/", i + 2);
      push("comment", end === -1 ? text.length : end + 2);
    } else if (c === "'") {
      push("string", quotedEnd(text, i, "'"));
    } else if (c === '"' || c === "`") {
      push("quoted", quotedEnd(text, i, c));
    } else if (c === "$" && next === "$") {
      const end = text.indexOf("$$", i + 2);
      push("string", end === -1 ? text.length : end + 2);
    } else if (c === "?") {
      push("param", i + 1);
    } else if (c === "$" && /[0-9A-Za-z_]/.test(next)) {
      let end = i + 1;
      while (end < text.length && /[0-9A-Za-z_]/.test(text[end]!)) end += 1;
      push("param", end);
    } else if (/[0-9]/.test(c) || (c === "." && /[0-9]/.test(next))) {
      const match = /^(0x[0-9a-f]+|(\d+\.?\d*|\.\d+)(e[+-]?\d+)?)/i.exec(text.slice(i, i + 64));
      push("number", i + (match?.[0].length ?? 1));
    } else if (IDENT_START.test(c)) {
      let end = i + 1;
      while (end < text.length && IDENT_PART.test(text[end]!)) end += 1;
      const word = text.slice(i, end).toUpperCase();
      const qualified = significant?.text === ".";
      const type: TokenType = qualified
        ? "ident"
        : nextNonSpace(text, end) === "(" && FUNCTIONS.has(word)
          ? "function"
          : KEYWORDS.has(word)
            ? "keyword"
            : "ident";
      push(type, end);
    } else if (OPERATOR_CHARS.has(c)) {
      const op = OPERATORS.find((o) => text.startsWith(o, i));
      push("operator", i + (op?.length ?? 1));
    } else {
      push("punct", i + 1);
    }
  }
  return tokens;
}

/** Unquotes a quoted identifier token's text ("a""b" -> a"b). */
export function unquote(text: string): string {
  const quote = text[0];
  if ((quote !== '"' && quote !== "`") || text.length < 2) return text;
  const inner = text.endsWith(quote) ? text.slice(1, -1) : text.slice(1);
  return inner.replaceAll(quote + quote, quote);
}

/** An identifier as it must be typed: bare when simple, else double-quoted. */
export function quoteIdent(name: string): string {
  return /^[A-Za-z_][A-Za-z0-9_]*$/.test(name) && !RESERVED.has(name.toUpperCase()) ? name : `"${name.replaceAll('"', '""')}"`;
}

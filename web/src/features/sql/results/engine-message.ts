// Statement errors as people read them. Engines answer with their own
// prefixes, error codes, build versions, hints and stack traces; the console
// shows a short title and the one sentence that says what is wrong, never
// the engine's internals (conventions.md: inline errors in plain words).

const PREFIXES: [RegExp, string][] = [
  [/^(parser error|syntax error)\b:?\s*/i, "Syntax error"],
  [/^catalog error:\s*/i, "Unknown name"],
  [/^binder error:\s*/i, "Unknown name or wrong type"],
  [/^conversion error:\s*/i, "Conversion error"],
  [/^(invalid input|out of range) error:\s*/i, "Invalid value in the data"],
  [/^not implemented error:\s*/i, "Not supported"],
];

const MAX = 320;

/**
 * The first meaningful sentence of an engine message: wrappers such as
 * "query failed:", "Code: 62. DB::Exception:", trailing "(SYNTAX_ERROR)" and
 * "(version ...)" markers, hints after a blank line, caret lines and stack
 * traces are dropped; the rest is capped.
 */
export function cleanEngineMessage(message: string): string {
  let text = message.replace(/\r/g, "").trim();
  text = text.replace(/^query failed:\s*/i, "");
  text = text.replace(/Code:\s*\d+\.\s*DB::Exception:\s*/g, "");
  text = text.replace(/\s*Stack trace[\s\S]*$/i, "");
  text = text.split(/\n\s*\n/)[0] ?? text;
  text = text.replace(/\n\s*LINE \d+:[\s\S]*$/, "");
  text = text.replace(/\s*\(version\b[\s\S]*$/i, "");
  text = text.replace(/\s*\([A-Z][A-Z0-9_]{2,}\)\s*\.?$/, "");
  text = text.replace(/\s+/g, " ").trim();
  return text.length > MAX ? `${text.slice(0, MAX - 3)}...` : text;
}

/** A title naming the kind of failure when the message says it, and the message without that prefix. */
export function describeEngineMessage(message: string): { title: string | null; detail: string } {
  const clean = cleanEngineMessage(message);
  for (const [pattern, title] of PREFIXES) {
    if (pattern.test(clean)) return { title, detail: clean.replace(pattern, "").replace(/^./, (c) => c.toUpperCase()) };
  }
  return { title: null, detail: clean };
}

import { quoteIdent, tokenize, unquote } from "./sql-lexer";
import { lineSpan, splitStatements, statementAt } from "./statements";

const kinds = (text: string) => tokenize(text).filter((t) => t.type !== "space").map((t) => `${t.type}:${t.text}`);

describe("SQL lexer", () => {
  it("tells keywords, functions, names, literals and comments apart", () => {
    expect(kinds("SELECT count(*), o.select FROM demo.sales.orders o -- note")).toEqual([
      "keyword:SELECT",
      "function:count",
      "punct:(",
      "operator:*",
      "punct:)",
      "punct:,",
      "ident:o",
      "punct:.",
      "ident:select",
      "keyword:FROM",
      "ident:demo",
      "punct:.",
      "ident:sales",
      "punct:.",
      "ident:orders",
      "ident:o",
      "comment:-- note",
    ]);
    expect(kinds(`'it''s' "a ""b""" 1.5e3 $1 ? /* c */ ::`)).toEqual([
      "string:'it''s'",
      'quoted:"a ""b"""',
      "number:1.5e3",
      "param:$1",
      "param:?",
      "comment:/* c */",
      "operator:::",
    ]);
  });

  it("never fails on unterminated input and covers every character", () => {
    for (const text of ["SELECT 'open", "/* open", '"open', "a $ b"]) {
      const tokens = tokenize(text);
      expect(tokens.map((t) => t.text).join("")).toBe(text);
    }
  });

  it("quotes names only when they need it", () => {
    expect(quoteIdent("orders")).toBe("orders");
    expect(quoteIdent("date")).toBe("date");
    expect(quoteIdent("select")).toBe('"select"');
    expect(quoteIdent('my "t"')).toBe('"my ""t"""');
    expect(unquote('"my ""t"""')).toBe('my "t"');
  });
});

describe("statements", () => {
  const text = "SELECT 1;\n\nSELECT ';' AS s; -- x;\nSELECT 3";

  it("splits on top-level semicolons only", () => {
    expect(splitStatements(text).map((s) => s.text)).toEqual(["SELECT 1", "SELECT ';' AS s", "-- x;\nSELECT 3"]);
    expect(splitStatements("  ;; -- only a comment\n")).toEqual([]);
  });

  it("finds the statement at the cursor", () => {
    const statements = splitStatements(text);
    expect(statementAt(statements, 0)?.text).toBe("SELECT 1");
    expect(statementAt(statements, 10)?.text).toBe("SELECT 1");
    expect(statementAt(statements, text.indexOf("AS"))?.text).toBe("SELECT ';' AS s");
    expect(statementAt(statements, text.length)?.text).toBe("-- x;\nSELECT 3");
    expect(statementAt([], 3)).toBeNull();
    expect(lineSpan(text, statements[2]!)).toEqual({ first: 2, last: 3 });
  });
});

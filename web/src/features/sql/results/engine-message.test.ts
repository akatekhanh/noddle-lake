import { cleanEngineMessage, describeEngineMessage } from "./engine-message";

describe("engine messages", () => {
  it("drops serving-engine codes, exception names and build versions", () => {
    const raw =
      "query failed: Code: 62. DB::Exception: Syntax error: failed at position 133 ('k'): 'k': 1} AS st. Expected one of: end of query. (SYNTAX_ERROR) (version 24.8.1 (official build))";
    expect(cleanEngineMessage(raw)).toBe("Syntax error: failed at position 133 ('k'): 'k': 1} AS st. Expected one of: end of query.");
  });

  it("keeps the first paragraph of a warehouse error and names its kind", () => {
    const raw = 'Catalog Error: Scalar Function with name "foo" does not exist!\n\nPlease try installing and loading the icu extension by running:\nINSTALL icu;';
    expect(describeEngineMessage(raw)).toEqual({ title: "Unknown name", detail: 'Scalar Function with name "foo" does not exist!' });
    expect(describeEngineMessage('Parser Error: syntax error at or near "fro"\nLINE 1: select 1 fro\n                 ^')).toEqual({
      title: "Syntax error",
      detail: 'Syntax error at or near "fro"',
    });
    expect(describeEngineMessage("Conversion Error: Could not convert string 'x' to INT32").title).toBe("Conversion error");
  });

  it("leaves plain messages alone and caps long ones", () => {
    expect(describeEngineMessage("only SELECT queries are served")).toEqual({ title: null, detail: "only SELECT queries are served" });
    expect(cleanEngineMessage("x".repeat(500))).toHaveLength(320);
  });
});

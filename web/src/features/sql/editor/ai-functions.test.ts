import { aiCallsIn, aiFunction, AI_FUNCTIONS, callAt, signatureOf, vectorSearchArgsAt } from "./ai-functions";
import { completionContext } from "./completion-context";
import { tokenize } from "./sql-lexer";
import { suggest, type Metadata } from "./suggestions";

const end = (text: string) => text.length;
const args = (text: string, cursor = end(text)) => vectorSearchArgsAt(text, tokenize(text), cursor);

describe("AI functions", () => {
  it("lists every function of the contract with a signature", () => {
    expect(AI_FUNCTIONS.map((f) => f.name)).toEqual([
      "ai_query",
      "ai_gen",
      "ai_classify",
      "ai_extract",
      "ai_summarize",
      "ai_translate",
      "ai_mask",
      "ai_similarity",
      "ai_analyze_sentiment",
      "ai_fix_grammar",
      "vector_search",
    ]);
    expect(signatureOf(aiFunction("AI_GEN")!)).toBe("ai_gen(prompt VARCHAR) -> VARCHAR");
    expect(signatureOf(aiFunction("ai_similarity")!)).toBe("ai_similarity(a VARCHAR, b VARCHAR) -> DOUBLE");
  });

  it("finds calls, never in strings, comments or after a dot", () => {
    expect(aiCallsIn(tokenize("SELECT ai_gen(x), AI_CLASSIFY(y, ['a']), ai_gen(z) FROM t"))).toEqual(["ai_gen", "ai_classify"]);
    expect(aiCallsIn(tokenize("SELECT 'ai_gen(x)' -- ai_query(a, b)\nFROM t"))).toEqual([]);
    expect(aiCallsIn(tokenize("SELECT s.ai_gen(x), ai_gen AS col FROM t"))).toEqual([]);
    expect(aiCallsIn(tokenize("SELECT * FROM vector_search(index => 'a.b.c', query_text => 'q')"))).toEqual(["vector_search"]);
  });

  it("knows the call and argument around the cursor", () => {
    const text = "SELECT ai_query('ep', concat('a', b), ";
    expect(callAt(tokenize(text), end(text))).toMatchObject({ name: "ai_query", start: 7, arg: 2, atArgStart: true });
    expect(callAt(tokenize(text), 34)).toMatchObject({ name: "concat", arg: 1 });
    expect(callAt(tokenize("SELECT ai_gen(x) FROM t"), 23)).toBeNull();
  });

  it("offers vector_search's named arguments not given yet", () => {
    expect(args("SELECT * FROM vector_search(")?.items.map((i) => i.label)).toEqual([
      "index =>",
      "query_text =>",
      "num_results =>",
      "query_type =>",
      "filters =>",
    ]);
    const typed = "SELECT * FROM vector_search(index => 'a.b.c', query_te";
    expect(args(typed)).toEqual({ from: typed.length - 8, items: [{ label: "query_text =>", insert: "query_text => ", detail: "text to search for" }] });
    expect(args("SELECT * FROM vector_search(index => 'a.b.c', ")?.items.map((i) => i.label)).not.toContain("index =>");
    // After a value, inside a string, or in another call: nothing.
    expect(args("SELECT * FROM vector_search(index => ")).toBeNull();
    expect(args("SELECT * FROM vector_search(index => 'a.b")).toBeNull();
    expect(args("SELECT * FROM read_csv(")).toBeNull();
  });

  it("completes AI function names with their signature", () => {
    const meta: Metadata = { catalogs: [], schemas: () => [], tables: () => [] };
    const text = "SELECT ai_cl";
    const items = suggest(completionContext(text, text.length)!, meta, { catalog: "", schema: "" }).items;
    expect(items[0]).toMatchObject({
      label: "ai_classify",
      insert: "ai_classify(",
      kind: "function",
      detail: "AI function",
      info: { signature: "ai_classify(text VARCHAR, labels VARCHAR[]) -> VARCHAR" },
    });
    const from = "SELECT * FROM vec";
    const table = suggest(completionContext(from, from.length)!, meta, { catalog: "", schema: "" }).items;
    expect(table.find((i) => i.label === "vector_search")).toMatchObject({ detail: "table function", insert: "vector_search(" });
  });
});

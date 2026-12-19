import { CompletionContext } from "@codemirror/autocomplete";
import { EditorState } from "@codemirror/state";
import type { Metadata } from "../suggestions";
import { sqlCompletionSource } from "./completion-source";
import { signatureAt, signatureHelp, signatureTooltip } from "./signature-help";
import { parsedSql, runnableIn, sqlLanguage } from "./sql-language";

const stateOf = (doc: string, anchor = doc.length, head = anchor) => EditorState.create({ doc, selection: { anchor, head }, extensions: [sqlLanguage()] });

describe("SQL language support", () => {
  it("keeps tokens and statements of the document in step with edits", () => {
    const state = stateOf("SELECT 1; SELECT 2");
    expect(parsedSql(state).statements.map((s) => s.text)).toEqual(["SELECT 1", "SELECT 2"]);
    const next = state.update({ changes: { from: state.doc.length, insert: "; SELECT 3" } }).state;
    expect(parsedSql(next).statements).toHaveLength(3);
    expect(parsedSql(next).tokens.at(-1)!.text).toBe("3");
  });

  it("runs the selection, else the statement at the cursor", () => {
    expect(runnableIn(stateOf("SELECT 1; SELECT 2", 3))).toBe("SELECT 1");
    expect(runnableIn(stateOf("SELECT 1; SELECT 2", 10, 18))).toBe("SELECT 2");
    expect(runnableIn(stateOf("SELECT 1;  "))).toBe("SELECT 1");
    expect(runnableIn(stateOf("  "))).toBe("");
  });
});

describe("completion source", () => {
  const meta: Metadata = {
    catalogs: ["demo"],
    schemas: (catalog) => (catalog === "demo" ? ["sales"] : undefined),
    tables: () => [{ name: "orders", columns: [] }],
  };
  const load = vi.fn(async () => undefined);
  const source = sqlCompletionSource({ defaults: () => ({ catalog: "", schema: "" }), metadata: () => meta, load });
  const complete = (doc: string, explicit = false) => {
    const state = stateOf(doc);
    return source(new CompletionContext(state, doc.length, explicit));
  };

  it("opens on a dot or two typed letters, and always on request", async () => {
    expect(await complete("SELECT * FROM demo.")).toMatchObject({ from: 19, filter: false, options: [{ label: "sales", type: "schema", detail: "demo" }] });
    expect(await complete("SELECT d")).toBeNull();
    expect(await complete("SELECT * FROM demo.sales ")).toBeNull();
    expect((await complete("SELECT d", true))?.options.map((o) => o.label)).toContain("demo");
    expect(await complete("SELECT 'de")).toBeNull();
  });

  it("asks for listings it lacks before answering", async () => {
    await complete("SELECT * FROM other.");
    expect(load).toHaveBeenCalledWith([{ kind: "schemas", catalog: "other" }]);
  });
});

describe("AI functions in the editor", () => {
  const meta: Metadata = { catalogs: [], schemas: () => [], tables: () => [] };
  const source = sqlCompletionSource({ defaults: () => ({ catalog: "", schema: "" }), metadata: () => meta, load: async () => undefined });
  const complete = (doc: string, explicit = false) => source(new CompletionContext(stateOf(doc), doc.length, explicit));

  it("completes AI functions with signature help beside the list", async () => {
    const result = await complete("SELECT ai_su");
    const option = result!.options[0]!;
    expect(option).toMatchObject({ label: "ai_summarize", apply: "ai_summarize(", type: "function", detail: "AI function" });
    const info = (option.info as () => HTMLElement)();
    expect(info.textContent).toContain("ai_summarize(text VARCHAR, [max_words INTEGER = 50]) -> VARCHAR");
    expect(info.textContent).toContain("at most max_words words");
  });

  it("offers vector_search's named arguments as soon as its parenthesis opens", async () => {
    expect((await complete("SELECT * FROM vector_search("))?.options.map((o) => o.label)).toEqual([
      "index =>",
      "query_text =>",
      "num_results =>",
      "query_type =>",
      "filters =>",
    ]);
    expect(await complete("SELECT * FROM vector_search(index => 'a.b.c', query_text => 'q', num_results => 5, query_type => 'ANN', filters => '{}', ")).toBeNull();
    const typed = await complete("SELECT * FROM vector_search(index => 'a.b.c', nu");
    expect(typed).toMatchObject({ options: [{ label: "num_results =>", apply: "num_results => ", type: "argument" }] });
  });

  it("shows the signature with the current argument while the editor has focus", () => {
    const focused = (doc: string, at = doc.length) => {
      const state = EditorState.create({ doc, selection: { anchor: at }, extensions: [sqlLanguage(), signatureHelp()] });
      return state.update({ effects: [], selection: { anchor: at } }).state;
    };
    const doc = "SELECT ai_query('chat', prompt, ";
    expect(signatureAt(focused(doc))).toMatchObject({ fn: { name: "ai_query" }, arg: 2, pos: 7 });
    expect(signatureAt(focused("SELECT upper(x"))).toBeNull();
    expect(signatureAt(focused("SELECT ai_gen(x) FROM t"))).toBeNull();
    // Without focus no tooltip is shown; moving the cursor in the editor shows it above the call.
    expect(signatureTooltip(focused(doc))).toBeNull();
    const moved = focused(doc).update({ selection: { anchor: doc.length }, userEvent: "select" }).state;
    expect(signatureTooltip(moved)).toMatchObject({ pos: 7, above: true });
  });
});

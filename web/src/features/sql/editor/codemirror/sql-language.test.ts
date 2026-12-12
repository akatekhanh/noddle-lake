import { CompletionContext } from "@codemirror/autocomplete";
import { EditorState } from "@codemirror/state";
import type { Metadata } from "../suggestions";
import { sqlCompletionSource } from "./completion-source";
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

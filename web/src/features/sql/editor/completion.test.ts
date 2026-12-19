import { completionContext, tableRefs } from "./completion-context";
import { tokenize } from "./sql-lexer";
import { resolveRef, suggest, type Metadata } from "./suggestions";

const at = (text: string) => completionContext(text, text.length);

describe("completion context", () => {
  it("reads the dotted name at the cursor and the clause", () => {
    expect(at("SELECT * FROM demo.sa")).toMatchObject({ qualifiers: ["demo"], partial: "sa", from: 19, clause: "table" });
    expect(at("SELECT * FROM demo.sales.")).toMatchObject({ qualifiers: ["demo", "sales"], partial: "", clause: "table" });
    expect(at('SELECT o."re')).toMatchObject({ qualifiers: ["o"], partial: "re" });
    expect(at("SELECT id FROM t WHERE re")).toMatchObject({ qualifiers: [], partial: "re", clause: "column" });
    expect(at("SELECT 'demo.")).toBeNull();
    expect(at("SELECT 1 -- demo.")).toBeNull();
    expect(at("SELECT 1.")).toBeNull();
  });

  it("only looks at the statement around the cursor", () => {
    const text = "SELECT * FROM a.b.c x; SELECT x.";
    expect(completionContext(text, text.length)?.tables).toEqual([]);
    expect(completionContext(text, 8)?.tables).toEqual([{ parts: ["a", "b", "c"], alias: "x" }]);
  });

  it("collects FROM and JOIN tables with aliases", () => {
    const tokens = tokenize('SELECT 1 FROM demo.sales.orders AS o JOIN "my t" ON true, other WHERE x');
    expect(tableRefs(tokens)).toEqual([
      { parts: ["demo", "sales", "orders"], alias: "o" },
      { parts: ["my t"], alias: null },
    ]);
    expect(tableRefs(tokenize("SELECT * FROM a, b c WHERE 1"))).toEqual([
      { parts: ["a"], alias: null },
      { parts: ["b"], alias: "c" },
    ]);
  });
});

describe("suggestions", () => {
  const meta: Metadata = {
    catalogs: ["demo", "hr"],
    schemas: (catalog) => (catalog === "demo" ? ["sales", "ml"] : undefined),
    tables: (catalog, schema) =>
      catalog === "demo" && schema === "sales"
        ? [{ name: "orders", columns: [{ name: "id", type: "int" }, { name: "region", type: "string" }] }]
        : undefined,
  };
  const none = { catalog: "", schema: "" };
  const labels = (text: string, defaults = none) => suggest(at(text)!, meta, defaults).items.map((i) => `${i.kind}:${i.label}`);

  it("offers schemas, tables and columns along a dotted name", () => {
    expect(labels("SELECT * FROM demo.")).toEqual(["schema:sales", "schema:ml"]);
    expect(labels("SELECT * FROM demo.sales.o")).toEqual(["table:orders"]);
    expect(labels("SELECT demo.sales.orders.")).toEqual(["column:id", "column:region"]);
    const text = "SELECT o.r FROM demo.sales.orders o";
    expect(suggest(completionContext(text, 10)!, meta, none).items.map((i) => i.label)).toEqual(["region"]);
  });

  it("offers the statement's columns and keywords for a bare word", () => {
    const text = "SELECT re";
    const context = { ...at(text)!, tables: [{ parts: ["demo", "sales", "orders"], alias: "o" }] };
    const items = suggest(context, meta, none).items.map((i) => `${i.kind}:${i.label}`);
    expect(items.slice(0, 2)).toEqual(["column:region", "keyword:recursive"]);
  });

  it("asks for listings it does not have and resolves unqualified names with the defaults", () => {
    expect(suggest(at("SELECT * FROM hr.")!, meta, none).needs).toEqual([{ kind: "schemas", catalog: "hr" }]);
    expect(suggest(at("SELECT * FROM ")!, meta, { catalog: "demo", schema: "sales" }).items.map((i) => i.label)).toContain("orders");
    expect(resolveRef(["orders"], { catalog: "demo", schema: "sales" })).toEqual({ catalog: "demo", schema: "sales", table: "orders" });
    expect(resolveRef(["orders"], none)).toBeNull();
  });

  it("lists tables the caller may not read last, locked", () => {
    const locked: Metadata = {
      ...meta,
      tables: () => [
        { name: "audit", columns: [], locked: true },
        { name: "orders", columns: [] },
        { name: "archive", columns: [] },
      ],
    };
    const items = suggest(at("SELECT * FROM demo.sales.")!, locked, none).items;
    expect(items.map((i) => i.label)).toEqual(["orders", "archive", "audit"]);
    expect(items[2]).toMatchObject({ locked: true, detail: "no SELECT" });
    expect(items[0]!.locked).toBeUndefined();
  });

  it("closes when the only match is already typed", () => {
    expect(labels("SELECT * FROM demo.sales.orders")).toEqual([]);
  });
});

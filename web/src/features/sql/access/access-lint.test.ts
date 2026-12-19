import { BROWSE_ONLY_HINT } from "@/components/patterns";
import { accessDiagnostics, explainRefusal, issueMessage } from "./access-lint";
import { createLimiter } from "./limiter";
import { lockReason, type AccessResolver, type TableAccess } from "./table-access";
import { fullNameOf, tableReferences } from "./table-refs";

const names = (text: string) => tableReferences(text).map((r) => `${r.write ? "w" : "r"}:${r.parts.join(".")}`);

describe("table references", () => {
  it("reads FROM lists, JOINs and their positions", () => {
    const text = "SELECT * FROM demo.sales.orders o CROSS JOIN sales.customers c, items";
    const refs = tableReferences(text);
    expect(refs.map((r) => r.parts.join("."))).toEqual(["demo.sales.orders", "sales.customers", "items"]);
    expect(text.slice(refs[0]!.from, refs[0]!.to)).toBe("demo.sales.orders");
    expect(names("select 1 from a, b x, c as y where 1")).toEqual(["r:a", "r:b", "r:c"]);
    expect(names('select * from "My Cat".s."T 1"')).toEqual(["r:My Cat.s.T 1"]);
  });

  it("marks write targets: INSERT / MERGE INTO, UPDATE, DELETE FROM, INSERT OVERWRITE", () => {
    expect(names("INSERT INTO demo.s.t SELECT * FROM demo.s.u")).toEqual(["w:demo.s.t", "r:demo.s.u"]);
    expect(names("UPDATE t SET a = 1 FROM u WHERE t.id = u.id")).toEqual(["w:t", "r:u"]);
    expect(names("DELETE FROM t WHERE id IN (SELECT id FROM u)")).toEqual(["w:t", "r:u"]);
    expect(names("MERGE INTO t USING s ON t.id = s.id WHEN MATCHED THEN DELETE")).toEqual(["w:t", "r:s"]);
    expect(names("INSERT OVERWRITE TABLE t SELECT 1")).toEqual(["w:t"]);
  });

  it("skips subqueries, table functions, file strings, JOIN USING and WITH names", () => {
    expect(names("SELECT * FROM (SELECT * FROM a) x, b")).toEqual(["r:a", "r:b"]);
    expect(names("SELECT * FROM read_parquet('s3://x/*.parquet')")).toEqual([]);
    expect(names("SELECT * FROM 'data.csv'")).toEqual([]);
    expect(names("SELECT * FROM range(10)")).toEqual([]);
    expect(names("SELECT * FROM a JOIN b USING (id)")).toEqual(["r:a", "r:b"]);
    expect(names("WITH recent AS (SELECT * FROM demo.s.orders), x(a) AS (SELECT 1) SELECT * FROM recent JOIN x ON true")).toEqual(["r:demo.s.orders"]);
    expect(names("SELECT * FROM a -- FROM hidden\n; SELECT * FROM b")).toEqual(["r:a", "r:b"]);
    expect(names("SELECT * FROM a.b.c.d")).toEqual([]);
  });

  it("resolves short names against the tab's catalog and schema, lower-cased", () => {
    const context = { catalog: "demo", schema: "sales" };
    expect(fullNameOf(["Orders"], context)).toBe("demo.sales.orders");
    expect(fullNameOf(["hr", "people"], context)).toBe("demo.hr.people");
    expect(fullNameOf(["x", "y", "z"], { catalog: "", schema: "" })).toBe("x.y.z");
    expect(fullNameOf(["orders"], { catalog: "demo", schema: "" })).toBeNull();
    expect(fullNameOf(["information_schema", "tables"], context)).toBeNull();
  });
});

const visible = (fullName: string, select: boolean | null, modify: boolean | null = select, owner: string | null = "bob", browseOnly = false): TableAccess => ({
  kind: "visible",
  fullName,
  owner,
  browseOnly,
  select,
  modify,
});

const fake = (answers: Record<string, TableAccess>) => {
  const calls: string[] = [];
  const resolve: AccessResolver = async (fullName) => {
    calls.push(fullName);
    return answers[fullName] ?? { kind: "missing", fullName };
  };
  return { resolve, calls };
};

describe("access diagnostics", () => {
  const context = { catalog: "demo", schema: "sales" };

  it("errors on tables the caller cannot resolve, warns on missing SELECT and MODIFY", async () => {
    const { resolve, calls } = fake({
      "demo.sales.orders": visible("demo.sales.orders", false),
      "demo.sales.items": visible("demo.sales.items", true, false),
      "demo.sales.ok": visible("demo.sales.ok", true),
    });
    const text = "INSERT INTO items SELECT * FROM orders JOIN ok ON true JOIN demo.sales.secret ON true JOIN orders o2 ON true";
    const found = await accessDiagnostics(text, context, resolve);
    expect(found.map((d) => [d.severity, d.message])).toEqual([
      ["warning", "You don't have MODIFY on demo.sales.items. Ask its owner bob or a catalog admin."],
      ["warning", "You don't have SELECT on demo.sales.orders. Ask its owner bob or a catalog admin."],
      ["error", "demo.sales.secret: not found, or you may not browse it."],
      ["warning", "You don't have SELECT on demo.sales.orders. Ask its owner bob or a catalog admin."],
    ]);
    expect(text.slice(found[2]!.from, found[2]!.to)).toBe("demo.sales.secret");
    // Each table is looked up once.
    expect(calls.sort()).toEqual(["demo.sales.items", "demo.sales.ok", "demo.sales.orders", "demo.sales.secret"]);
  });

  it("says nothing when a lookup fails or the privilege is not known", async () => {
    const { resolve } = fake({ "demo.sales.a": { kind: "unknown", fullName: "demo.sales.a" }, "demo.sales.b": visible("demo.sales.b", null) });
    expect(await accessDiagnostics("SELECT * FROM a, b", context, resolve)).toEqual([]);
    const throwing: AccessResolver = () => Promise.reject(new Error("offline"));
    expect(await accessDiagnostics("SELECT * FROM a", context, throwing)).toEqual([]);
  });

  it("names browse-only tables and an unknown owner", () => {
    expect(issueMessage({ fullName: "demo.s.t", problem: "SELECT", owner: null, browseOnly: true })).toBe(
      "You don't have SELECT on demo.s.t (browse only). Ask its owner or a catalog admin.",
    );
    expect(lockReason(visible("demo.s.t", false, false, "bob", true))).toBe(`${BROWSE_ONLY_HINT} Ask its owner bob or a catalog admin.`);
    expect(lockReason(visible("demo.s.t", false))).toBe("You don't have SELECT on this table. Ask its owner bob or a catalog admin.");
    expect(lockReason(visible("demo.s.t", null))).toBeNull();
  });

  it("explains a refusal by the table lacking the privilege, before a missing one", async () => {
    const { resolve } = fake({ "demo.sales.orders": visible("demo.sales.orders", false) });
    const issue = await explainRefusal("SELECT * FROM nope JOIN orders ON true", context, resolve);
    expect(issue).toMatchObject({ fullName: "demo.sales.orders", problem: "SELECT", owner: "bob" });
    expect(await explainRefusal("SELECT 1", context, resolve)).toBeNull();
  });
});

describe("limiter", () => {
  it("runs at most N tasks at once, in order", async () => {
    const run = createLimiter(2);
    let active = 0;
    let peak = 0;
    const order: number[] = [];
    const task = (n: number) => async () => {
      active += 1;
      peak = Math.max(peak, active);
      await new Promise((resolve) => setTimeout(resolve, 5));
      order.push(n);
      active -= 1;
      return n;
    };
    const results = await Promise.all([1, 2, 3, 4, 5].map((n) => run(task(n))));
    expect(results).toEqual([1, 2, 3, 4, 5]);
    expect(peak).toBe(2);
    expect(order[0]).toBe(1);
    await expect(run(() => Promise.reject(new Error("x")))).rejects.toThrow("x");
    expect(await run(async () => "after")).toBe("after");
  });
});

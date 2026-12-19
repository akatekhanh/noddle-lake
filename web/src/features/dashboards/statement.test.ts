import type { Dataset, Definition } from "./api";
import { bareSql, datasetRequest, filterOptionsRequest, quoteIdent } from "./statement";

const sales: Dataset = {
  name: "sales",
  sql: "SELECT region, day, amount FROM main.shop.orders WHERE day >= :since;\n",
  parameters: [{ name: "since", type: "date", default: "2026-01-01" }],
};
const def: Pick<Definition, "filters" | "datasets"> = {
  datasets: [sales],
  filters: [
    { id: "region", kind: "field", column: "region", datasets: ["sales"], default: null },
    { id: "from", kind: "parameter", parameter: "since", datasets: ["sales"], default: null },
  ],
};

describe("datasetRequest", () => {
  it("binds parameter defaults with their SQL type", () => {
    const r = datasetRequest(def, sales, {});
    expect(r.statement).toBe("SELECT region, day, amount FROM main.shop.orders WHERE day >= :since");
    expect(r.parameters).toEqual([{ name: "since", value: "2026-01-01", type: "DATE" }]);
  });

  it("sets a parameter from a parameter filter and narrows by a field filter through bound parameters", () => {
    const hostile = "eu' OR '1'='1";
    const r = datasetRequest(def, sales, { from: "2026-06-01", region: hostile });
    expect(r.statement).toBe('SELECT * FROM (\nSELECT region, day, amount FROM main.shop.orders WHERE day >= :since\n) AS _d WHERE "region" = :__f_region');
    // The value never enters the SQL text.
    expect(r.statement).not.toContain(hostile);
    expect(r.parameters).toEqual([
      { name: "since", value: "2026-06-01", type: "DATE" },
      { name: "__f_region", value: hostile },
    ]);
  });

  it("treats a cleared filter as unset and keeps the dataset's catalog and schema", () => {
    const r = datasetRequest(def, { ...sales, catalog: "main", schema: "shop" }, { region: null, from: "" });
    expect(r.statement).not.toContain("_d");
    expect(r.parameters?.[0]).toMatchObject({ value: "2026-01-01" });
    expect(r).toMatchObject({ catalog: "main", schema: "shop" });
  });

  it("lists a field filter's values under the other filters only", () => {
    const r = filterOptionsRequest(def, def.filters![0]!, { region: "eu" })!;
    expect(r.statement).toContain('SELECT DISTINCT "region" AS value FROM');
    expect(r.parameters?.map((p) => p.name)).toEqual(["since"]);
  });

  it("quotes identifiers and strips trailing semicolons", () => {
    expect(quoteIdent('we"ird')).toBe('"we""ird"');
    expect(bareSql("SELECT 1 ;  \n")).toBe("SELECT 1");
  });
});

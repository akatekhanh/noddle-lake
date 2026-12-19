import { CompletionContext } from "@codemirror/autocomplete";
import { EditorState } from "@codemirror/state";
import { QueryClientProvider } from "@tanstack/react-query";
import { renderHook } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import type { ReactNode } from "react";
import { makeQueryClient } from "@/lib/api/query-client";
import type { MetricView } from "@/lib/api/endpoints/metric-views";
import { seedCatalog, seedSchema, seedTable } from "@/test/msw/fake-db";
import { server } from "@/test/msw/server";
import { sqlCompletionSource } from "./codemirror/completion-source";
import { sqlLanguage } from "./codemirror/sql-language";
import { completionContext } from "./completion-context";
import { suggest, type Metadata, type MetricViewMeta } from "./suggestions";
import { useCatalogMetadata } from "./use-catalog-metadata";

const at = (text: string) => completionContext(text, text.length)!;

const SALES: MetricViewMeta = {
  dimensions: [
    { name: "region", comment: "Sales region" },
    { name: "order_day", comment: null },
  ],
  measures: [
    { name: "revenue", comment: "Gross revenue" },
    { name: "orders", comment: null },
  ],
};

const meta: Metadata = {
  catalogs: ["main"],
  schemas: () => ["sales"],
  tables: (catalog, schema) =>
    catalog === "main" && schema === "sales"
      ? [
          { name: "sales_metrics", columns: [{ name: "region", type: "string" }], metric: true },
          { name: "orders", columns: [{ name: "amount", type: "decimal" }] },
        ]
      : undefined,
  metricView: (catalog, schema, name) => (`${catalog}.${schema}.${name}` === "main.sales.sales_metrics" ? SALES : undefined),
};
const none = { catalog: "", schema: "" };
const items = (text: string, defaults = none, metadata = meta) => suggest(at(text), metadata, defaults).items.map((i) => `${i.kind}:${i.label}`);

describe("MEASURE completion context", () => {
  it("knows when the name is MEASURE's argument", () => {
    expect(at("SELECT MEASURE(").measure).toBe(true);
    expect(at("SELECT measure( rev").measure).toBe(true);
    expect(at("SELECT MEASURE(m.rev").measure).toBe(true);
    expect(at("SELECT SUM(rev").measure).toBe(false);
    expect(at("SELECT region, ").measure).toBe(false);
  });
});

describe("metric view suggestions", () => {
  it("offers MEASURE as a function", () => {
    expect(items("SELECT meas")).toContain("function:measure");
    expect(suggest(at("SELECT MEAS"), meta, none).items.find((i) => i.label === "MEASURE")).toMatchObject({ insert: "MEASURE(", kind: "function" });
  });

  it("offers only the view's measures inside MEASURE(, with their comments", () => {
    const text = "SELECT region, MEASURE( FROM main.sales.sales_metrics GROUP BY ALL";
    const cursor = "SELECT region, MEASURE(".length;
    const result = suggest(completionContext(text, cursor)!, meta, none);
    expect(result.items.map((i) => `${i.kind}:${i.label}:${i.detail}`)).toEqual(["measure:revenue:Gross revenue", "measure:orders:measure - sales_metrics"]);
    const typed = "SELECT MEASURE(rev FROM main.sales.sales_metrics";
    expect(suggest(completionContext(typed, "SELECT MEASURE(rev".length)!, meta, none).items.map((i) => i.label)).toEqual(["revenue"]);
  });

  it("offers the view's dimensions, not its measures, in column positions", () => {
    const text = "SELECT  FROM sales_metrics m";
    const result = suggest(completionContext(text, "SELECT ".length)!, meta, { catalog: "main", schema: "sales" });
    const columns = result.items.filter((i) => i.kind === "column" || i.kind === "measure");
    expect(columns.map((i) => `${i.kind}:${i.label}:${i.detail}`)).toEqual(["column:region:Sales region", "column:order_day:dimension - m"]);
    // Qualified by the alias, too; a plain table keeps its columns.
    expect(suggest(completionContext("SELECT m. FROM main.sales.sales_metrics m", "SELECT m.".length)!, meta, none).items.map((i) => i.label)).toEqual(["region", "order_day"]);
    expect(suggest(completionContext("SELECT o. FROM main.sales.orders o", "SELECT o.".length)!, meta, none).items.map((i) => i.label)).toEqual(["amount"]);
  });

  it("asks for a metric view's definition it does not have yet", () => {
    const unloaded: Metadata = { ...meta, metricView: () => undefined };
    const text = "SELECT MEASURE( FROM main.sales.sales_metrics";
    const result = suggest(completionContext(text, "SELECT MEASURE(".length)!, unloaded, none);
    expect(result.items).toEqual([]);
    expect(result.needs).toEqual([{ kind: "metric_view", catalog: "main", schema: "sales", name: "sales_metrics" }]);
  });
});

describe("completion source and MEASURE(", () => {
  const load = vi.fn(async () => undefined);
  const source = sqlCompletionSource({ defaults: () => ({ catalog: "main", schema: "sales" }), metadata: () => meta, load });
  const complete = (doc: string, cursor: number) => source(new CompletionContext(EditorState.create({ doc, selection: { anchor: cursor }, extensions: [sqlLanguage()] }), cursor, false));

  it("opens on a typed ( only for MEASURE", async () => {
    const doc = "SELECT MEASURE( FROM sales_metrics";
    expect((await complete(doc, "SELECT MEASURE(".length))?.options.map((o) => o.label)).toEqual(["revenue", "orders"]);
    expect(await complete("SELECT SUM( FROM sales_metrics", "SELECT SUM(".length)).toBeNull();
    expect(await complete("SELECT * FROM (", "SELECT * FROM (".length)).toBeNull();
    // One typed letter is enough inside MEASURE(.
    expect((await complete("SELECT MEASURE(o FROM sales_metrics", "SELECT MEASURE(o".length))?.options.map((o) => o.label)).toEqual(["orders"]);
  });
});

describe("metric views in the catalog metadata", () => {
  it("marks metric views in table listings and loads their definitions on demand", async () => {
    seedCatalog("main");
    seedSchema("main", "sales");
    seedTable("main", "sales", "orders");
    const table = seedTable("main", "sales", "sales_metrics");
    table.table_type = "METRIC_VIEW";
    const view = {
      table_id: table.table_id,
      name: "sales_metrics",
      catalog_name: "main",
      schema_name: "sales",
      full_name: "main.sales.sales_metrics",
      owner: "ann",
      definition: "",
      spec: { version: "0.1", source: "main.sales.orders", dimensions: [{ name: "region", expr: "source.region", comment: "Sales region" }], measures: [{ name: "revenue", expr: "SUM(source.amount)" }] },
      sources: ["main.sales.orders"],
    } as MetricView;
    server.use(http.get("*/api/2.1/unity-catalog/metric-views/:name", ({ params }) => (params.name === "main.sales.sales_metrics" ? HttpResponse.json(view) : HttpResponse.json({ error_code: "NOT_FOUND", message: "no" }, { status: 404 }))));
    const client = makeQueryClient(() => undefined);
    const wrapper = ({ children }: { children: ReactNode }) => <QueryClientProvider client={client}>{children}</QueryClientProvider>;
    const { result } = renderHook(() => useCatalogMetadata(), { wrapper });

    await result.current.load([{ kind: "tables", catalog: "main", schema: "sales" }]);
    const tables = result.current.metadata().tables("main", "sales")!;
    expect(tables.find((t) => t.name === "sales_metrics")?.metric).toBe(true);
    expect(tables.find((t) => t.name === "orders")?.metric).toBeUndefined();

    expect(result.current.metadata().metricView!("main", "sales", "sales_metrics")).toBeUndefined();
    await result.current.load([{ kind: "metric_view", catalog: "main", schema: "sales", name: "sales_metrics" }]);
    expect(result.current.metadata().metricView!("main", "sales", "sales_metrics")).toEqual({
      dimensions: [{ name: "region", comment: "Sales region" }],
      measures: [{ name: "revenue", comment: undefined }],
    });
    await result.current.load([{ kind: "metric_view", catalog: "main", schema: "sales", name: "gone" }]);
    expect(result.current.metadata().metricView!("main", "sales", "gone")).toBeNull();
  });
});

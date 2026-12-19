import { screen, within } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import type { MetricView, MetricViewValidation } from "@/lib/api/endpoints/metric-views";
import { db, seedCatalog, seedSchema, seedTable } from "@/test/msw/fake-db";
import { server } from "@/test/msw/server";
import { renderWithProviders } from "@/test/render";
import { TableDetail } from "../table/table-detail";

const UC = "*/api/2.1/unity-catalog";
const URL = "/w/default/catalog/sales/raw/sales_metrics";

const DEFINITION = `version: 0.1
source: sales.raw.orders
filter: status <> 'cancelled'
joins:
  - name: customers
    source: sales.raw.customers
    on: source.customer_id = customers.id
dimensions:
  - name: region
    expr: customers.region
    comment: Sales region
    synonyms: [area, territory]
measures:
  - name: revenue
    expr: SUM(source.amount)
    comment: Gross revenue
    format: currency:USD
`;

function seedMetricView(owner = "ann"): MetricView {
  const table = seedTable("sales", "raw", "sales_metrics", owner);
  table.table_type = "METRIC_VIEW";
  table.columns = [];
  const view: MetricView = {
    table_id: table.table_id!,
    name: "sales_metrics",
    catalog_name: "sales",
    schema_name: "raw",
    full_name: "sales.raw.sales_metrics",
    owner,
    comment: "Revenue by region",
    definition: DEFINITION,
    spec: {
      version: "0.1",
      source: "sales.raw.orders",
      filter: "status <> 'cancelled'",
      joins: [{ name: "customers", source: "sales.raw.customers", on: "source.customer_id = customers.id" }],
      dimensions: [{ name: "region", expr: "customers.region", comment: "Sales region", synonyms: ["area", "territory"] }],
      measures: [{ name: "revenue", expr: "SUM(source.amount)", comment: "Gross revenue", format: "currency:USD" }],
    },
    sources: ["sales.raw.customers", "sales.raw.orders"],
    created_at: 1_700_000_000_000,
  };
  server.use(http.get(`${UC}/metric-views/:name`, () => HttpResponse.json(view)));
  return view;
}

function answerValidation(result: MetricViewValidation) {
  const bodies: string[] = [];
  server.use(
    http.post(`${UC}/metric-views/validate`, async ({ request }) => {
      bodies.push(((await request.json()) as { definition: string }).definition);
      return HttpResponse.json(result);
    }),
  );
  return bodies;
}

describe("MetricViewDetail", () => {
  it("opens a metric view's table entry on its overview: dimensions, measures, sources, filter, joins", async () => {
    seedCatalog("sales");
    seedSchema("sales", "raw");
    seedMetricView();
    renderWithProviders(<TableDetail catalog="sales" schema="raw" table="sales_metrics" />, { url: URL });
    const dimensions = await screen.findByRole("table", { name: "Dimensions" });
    expect(screen.getByRole("heading", { name: "sales_metrics" })).toBeInTheDocument();
    expect(document.querySelector('[data-object-kind="metric_view"]')).not.toBeNull();

    const region = within(dimensions).getByText("region").closest("tr")!;
    expect(within(region).getByText("customers.region")).toBeInTheDocument();
    expect(within(region).getByText("Sales region")).toBeInTheDocument();
    expect(within(within(region).getByLabelText("Synonyms of region")).getByText("area")).toBeInTheDocument();

    const measures = screen.getByRole("table", { name: "Measures" });
    const revenue = within(measures).getByText("revenue").closest("tr")!;
    expect(within(revenue).getByText("SUM(source.amount)")).toBeInTheDocument();
    expect(within(revenue).getByText("currency USD")).toBeInTheDocument();

    const sources = screen.getByRole("list", { name: "Sources" });
    expect(within(sources).getByRole("link", { name: "sales.raw.orders" })).toHaveAttribute("href", "/w/default/catalog/sales/raw/orders");
    expect(screen.getByText("status <> 'cancelled'")).toBeInTheDocument();
    expect(within(screen.getByRole("table", { name: "Joins" })).getByText("ON source.customer_id = customers.id")).toBeInTheDocument();
    expect(screen.queryByRole("tab", { name: /Policies/ })).not.toBeInTheDocument();
  });

  it("checks the definition as it is edited and lists each problem with its YAML path", async () => {
    seedCatalog("sales");
    seedSchema("sales", "raw");
    seedMetricView();
    const bodies = answerValidation({
      valid: false,
      errors: [
        { path: "measures[0].expr", message: "A measure's expression must be an aggregate." },
        { path: "", message: "Not valid YAML." },
      ],
      sources: [],
    });
    renderWithProviders(<TableDetail catalog="sales" schema="raw" table="sales_metrics" />, { url: `${URL}?tab=definition` });
    const problems = await screen.findByRole("list", { name: "Definition problems" }, { timeout: 3000 });
    expect(within(problems).getByRole("button", { name: /measures\[0\]\.expr, line 15/ })).toBeInTheDocument();
    expect(within(problems).getByText("A measure's expression must be an aggregate.")).toBeInTheDocument();
    expect(within(problems).getByText("document")).toBeInTheDocument();
    expect(bodies[0]).toBe(DEFINITION);
    // Nothing changed yet: Save waits for an edit.
    expect(screen.getByRole("button", { name: "Save" })).toBeDisabled();
    expect(await screen.findByLabelText("Metric view definition")).toBeInTheDocument();
  });

  it("disables Save and Delete without MANAGE, naming the privilege and the owner", async () => {
    seedCatalog("sales", "bob");
    seedSchema("sales", "raw", "bob");
    seedMetricView("bob");
    db.current.grants["catalog:sales"] = [{ principal: "ann", privileges: ["USE CATALOG", "USE SCHEMA", "SELECT"] }];
    const { user } = renderWithProviders(<TableDetail catalog="sales" schema="raw" table="sales_metrics" />, { url: URL });
    await screen.findByRole("table", { name: "Dimensions" });
    const access = await screen.findByLabelText("Your access");
    expect(await within(access).findByText("SELECT")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Delete" })).toBeDisabled();
    expect(screen.getByText(/^Deleting needs MANAGE on table sales\.raw\.sales_metrics \(its owner holds it\)\. Ask its owner bob or a catalog admin\.$/)).toBeInTheDocument();

    await user.click(screen.getByRole("tab", { name: "Definition" }));
    expect(await screen.findByRole("button", { name: "Save" })).toBeDisabled();
    expect(screen.getByText(/^Editing the definition needs MANAGE on table sales\.raw\.sales_metrics/)).toBeInTheDocument();
    expect(screen.queryByRole("list", { name: "Definition problems" })).not.toBeInTheDocument();
    // SELECT is held, so the preview is not blocked on access (only on a warehouse).
    expect(screen.getByRole("button", { name: "Run preview" })).toBeDisabled();
    expect(await screen.findByText("No SQL warehouse you can use. Ask a workspace admin for CAN_USE on one.")).toBeInTheDocument();
  });
});

describe("Create metric view", () => {
  it("is offered on a table with SELECT and CREATE TABLE, drafted from its columns", async () => {
    seedCatalog("sales");
    seedSchema("sales", "raw");
    seedTable("sales", "raw", "orders");
    const bodies = answerValidation({ valid: true, errors: [], sources: ["sales.raw.orders"], spec: { version: "0.1", source: "sales.raw.orders", dimensions: [], measures: [] } });
    const { user } = renderWithProviders(<TableDetail catalog="sales" schema="raw" table="orders" />, { url: "/w/default/catalog/sales/raw/orders" });
    await vi.waitFor(() => expect(screen.getByRole("button", { name: "Create metric view" })).toBeEnabled());
    await user.click(screen.getByRole("button", { name: "Create metric view" }));
    expect(await screen.findByRole("dialog", { name: "Create metric view" })).toBeInTheDocument();
    expect(screen.getByLabelText(/^Name/)).toHaveValue("orders_metrics");
    expect(screen.getByLabelText(/^Schema/)).toHaveValue("raw");
    expect(await screen.findByText(/^Valid/, {}, { timeout: 3000 })).toBeInTheDocument();
    expect(bodies[0]).toContain("source: sales.raw.orders\n");
    expect(bodies[0]).toContain("  - name: region\n    expr: source.region\n");
    expect(bodies[0]).toContain("  - name: count\n    expr: COUNT(*)\n");
  });

  it("is disabled with the reason without CREATE TABLE on the schema", async () => {
    seedCatalog("sales", "bob");
    seedSchema("sales", "raw", "bob");
    seedTable("sales", "raw", "orders", "bob");
    db.current.grants["catalog:sales"] = [{ principal: "ann", privileges: ["USE CATALOG", "USE SCHEMA", "SELECT"] }];
    renderWithProviders(<TableDetail catalog="sales" schema="raw" table="orders" />, { url: "/w/default/catalog/sales/raw/orders" });
    const action = await screen.findByRole("button", { name: "Create metric view" });
    expect(action).toBeDisabled();
    expect(await screen.findByText(/^Creating a metric view here needs CREATE TABLE on schema sales\.raw/)).toBeInTheDocument();
  });
});

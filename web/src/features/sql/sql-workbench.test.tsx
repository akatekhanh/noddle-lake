import { screen, waitFor, within } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import { db, seedCatalog, seedMart, seedSchema, seedTable } from "@/test/msw/fake-db";
import { gateway } from "@/test/msw/fake-gateway";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { server } from "@/test/msw/server";
import { findSqlEditor, sqlText, typeSql } from "./editor/codemirror/testing";
import { SqlWorkbench } from "./sql-workbench";

const PATH = "/w/default/sql";
/** The Marts area's "Query in SQL editor" link for a mart. */
const MART_LINK = (name: string) => `${PATH}?mart=${name}`;

function serve(name: string, truncated = false) {
  gateway.results[name] = {
    columns: [
      { name: "id", type: "Int64" },
      { name: "region", type: "Nullable(String)" },
    ],
    rows: [
      [1, "eu"],
      [2, null],
    ],
    row_count: 2,
    truncated,
  };
}

describe("SqlWorkbench", () => {
  it("opens a catalog table from the Catalog explorer in a new tab without running it", async () => {
    renderWithProviders(<SqlWorkbench />, { url: `${PATH}?table=sales.raw.orders` });
    await findSqlEditor();
    await waitFor(() => expect(sqlText()).toBe("select * from sales.raw.orders limit 100"));
    expect(screen.getByRole("tab", { name: /orders/ })).toHaveAttribute("aria-selected", "true");
    expect(currentUrl().search).toBe("");
    expect(screen.queryByRole("table", { name: "Query results" })).not.toBeInTheDocument();
  });

  it("opens a metric view on its first dimension and measure, grouped (G1)", async () => {
    seedCatalog("sales");
    seedSchema("sales", "raw");
    const table = seedTable("sales", "raw", "sales_metrics");
    table.table_type = "METRIC_VIEW";
    const spec = {
      version: "0.1",
      source: "sales.raw.orders",
      dimensions: [
        { name: "region", expr: "source.region" },
        { name: "day", expr: "source.day" },
      ],
      measures: [{ name: "revenue", expr: "SUM(source.amount)" }],
    };
    const view = { table_id: table.table_id, name: "sales_metrics", catalog_name: "sales", schema_name: "raw", full_name: "sales.raw.sales_metrics", owner: "ann", definition: "", spec, sources: [], created_at: 1 };
    server.use(http.get("*/api/2.1/unity-catalog/metric-views/:name", () => HttpResponse.json(view)));
    renderWithProviders(<SqlWorkbench />, { url: `${PATH}?table=sales.raw.sales_metrics` });
    await findSqlEditor();
    await waitFor(() => expect(sqlText()).toBe("SELECT region, MEASURE(revenue) FROM sales.raw.sales_metrics GROUP BY ALL LIMIT 100"));
    expect(screen.getByRole("tab", { name: /sales_metrics/ })).toHaveAttribute("aria-selected", "true");
  });

  it("opens a mart from the Marts area in a new tab on the serving target and shows a dense grid", async () => {
    seedMart("orders", "sales.raw.orders");
    serve("orders");
    renderWithProviders(<SqlWorkbench />, { url: MART_LINK("orders") });
    const grid = await screen.findByRole("table", { name: "Query results" });
    expect(sqlText(await findSqlEditor())).toBe("select * from orders limit 100");
    expect(screen.getByRole("tab", { name: /orders/ })).toHaveAttribute("aria-selected", "true");
    expect(currentUrl().search).toBe("");
    expect(within(grid).getByText("NULL")).toHaveClass("italic");
    expect(within(grid).getAllByText("2").find((el) => el.tagName === "TD")).toHaveClass("text-right");
    expect(screen.getByRole("status")).toHaveTextContent("2 rows");
    expect(screen.queryByRole("note")).not.toBeInTheDocument();
    expect(gateway.calls[0]!.token).toBe(db.current.dataTokens[0]);
  });

  it("runs with Ctrl+Enter, reuses the data token and copies TSV", async () => {
    seedMart("orders", "sales.raw.orders");
    serve("orders", true);
    const { user } = renderWithProviders(<SqlWorkbench />, { url: PATH });
    await typeSql("SELECT id FROM orders");
    await user.keyboard("{Control>}{Enter}{/Control}");
    expect(await screen.findByRole("note")).toHaveTextContent("Truncated");
    await user.keyboard("{Control>}{Enter}{/Control}");
    await screen.findByRole("table", { name: "Query results" });
    expect(gateway.calls).toHaveLength(2);
    expect(db.current.dataTokens).toHaveLength(1);
    await user.click(screen.getByRole("button", { name: "Copy" }));
    await user.click(await screen.findByRole("menuitem", { name: "Copy as TSV" }));
    expect(await screen.findByText("Copied 2 rows as TSV.")).toBeInTheDocument();
    expect(await navigator.clipboard.readText()).toBe("id\tregion\n1\teu\n2\t");
  });

  it("mints a new data token when the gateway refuses the old one, without signing out", async () => {
    seedMart("orders", "sales.raw.orders");
    serve("orders");
    const onUnauthenticated = vi.fn();
    const { user } = renderWithProviders(<SqlWorkbench />, { url: MART_LINK("orders"), onUnauthenticated });
    await screen.findByRole("table", { name: "Query results" });
    db.current.dataTokens = ["revoked"];
    await user.click(screen.getByRole("button", { name: "Run" }));
    await screen.findByRole("table", { name: "Query results" });
    expect(gateway.calls.map((c) => c.token)).toEqual(["token-1", "token-1", "token-2"]);
    expect(onUnauthenticated).not.toHaveBeenCalled();
  });

  it("shows a refused mart query as an access cue, the server's words in a disclosure", async () => {
    seedMart("orders", "sales.raw.orders");
    gateway.force = { status: 403, code: "PERMISSION_DENIED", message: "PERMISSION_DENIED: you do not have SELECT on this table." };
    renderWithProviders(<SqlWorkbench />, { url: MART_LINK("orders") });
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Permission denied");
    expect(alert).toHaveTextContent("you do not have SELECT on this table.");
    expect(within(alert).getByText("Server message")).toBeInTheDocument();
  });

  it("keeps the server's sentence for a refusal that is not about a table", async () => {
    seedMart("orders", "sales.raw.orders");
    gateway.force = { status: 403, code: "PERMISSION_DENIED", message: "PERMISSION_DENIED: this query gateway serves another account." };
    renderWithProviders(<SqlWorkbench />, { url: MART_LINK("orders") });
    const alert = await screen.findByRole("alert");
    expect(within(alert).getAllByText(/this query gateway serves another account/)[0]).toBeVisible();
  });

  it("has no marts pane: the side panel is the catalog tree, and mart names complete on the serving target", async () => {
    // No warehouse: the tab runs over marts.
    seedMart("orders", "sales.raw.orders");
    renderWithProviders(<SqlWorkbench />, { url: PATH });
    expect(await screen.findByRole("tree", { name: "Catalog browser" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Create mart" })).not.toBeInTheDocument();
    await typeSql("select * from or");
    expect(await screen.findByRole("option", { name: /^orders/ })).toBeInTheDocument();
  });
});

import { screen, within } from "@testing-library/react";
import { computeState } from "@/test/msw/fake-compute";
import { db, seedCatalog, seedSchema, seedTable } from "@/test/msw/fake-db";
import { seedWarehouse, warehouseState } from "@/test/msw/fake-warehouse";
import { renderWithProviders } from "@/test/render";
import { findSqlEditor, selectSql, sqlText, typeSql } from "./editor/codemirror/testing";
import { SqlWorkbench } from "./sql-workbench";

const URL = "/w/default/sql";

async function ready(name = "analytics") {
  return screen.findByText(new RegExp(`Statements run on ${name} as you`));
}

describe("SQL editor on a warehouse", () => {
  it("runs a statement, polls until it finishes and shows typed results with duration and bytes", async () => {
    const warehouse = seedWarehouse();
    seedCatalog("sales");
    seedSchema("sales", "raw");
    warehouseState().next = { polls: 2 };
    const { user } = renderWithProviders(<SqlWorkbench />, { url: URL });
    await ready();
    await user.click(screen.getByRole("combobox", { name: "Catalog" }));
    await user.click(await screen.findByRole("option", { name: "sales" }));
    await user.click(screen.getByRole("combobox", { name: "Schema" }));
    await user.click(await screen.findByRole("option", { name: "raw" }));
    await typeSql("SELECT id, region FROM orders");
    await user.keyboard("{Control>}{Enter}{/Control}");

    expect(await screen.findByRole("button", { name: "Cancel" })).toBeInTheDocument();
    const grid = await screen.findByRole("table", { name: "Query results" }, { timeout: 4000 });
    expect(within(grid).getByText("BIGINT")).toBeInTheDocument();
    expect(within(grid).getByText("NULL")).toHaveClass("italic");
    expect(screen.getByRole("status")).toHaveTextContent("2 rows in 120 ms, 2.0 KB read");
    expect(warehouseState().executes[0]).toMatchObject({ warehouse_id: warehouse.id, statement: "SELECT id, region FROM orders", catalog: "sales", schema: "raw" });
    expect(warehouseState().polls.length).toBeGreaterThanOrEqual(2);
    // Results come from the data plane's gateway (fake-warehouse) with a data token.
    expect(warehouseState().tokens[0]).toBe(db.current.dataTokens[0]);

    await user.click(screen.getByRole("button", { name: "Copy" }));
    await user.click(await screen.findByRole("menuitem", { name: "Copy as CSV" }));
    expect(await navigator.clipboard.readText()).toBe("id,region\r\n1,eu\r\n2,");
  });

  it("cancels a running statement", async () => {
    seedWarehouse();
    warehouseState().next = { polls: 1000 };
    const { user } = renderWithProviders(<SqlWorkbench />, { url: URL });
    await ready();
    await typeSql("SELECT 1");
    await user.click(screen.getByRole("button", { name: "Run" }));
    expect(await screen.findByText(/^Running - /)).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Cancel" }));
    expect(await screen.findByText(/Cancelled after/)).toBeInTheDocument();
    expect(warehouseState().cancels).toHaveLength(1);
    expect(screen.queryByRole("button", { name: "Cancel" })).not.toBeInTheDocument();
  });

  it("starts a stopped warehouse on the first statement and waits for it", async () => {
    const warehouse = seedWarehouse({ state: "stopped" });
    warehouseState().next = { polls: 1 };
    const { user } = renderWithProviders(<SqlWorkbench />, { url: URL });
    expect(await screen.findByText(/Stopped. Your first statement starts it/)).toBeInTheDocument();
    await typeSql("SELECT 1");
    await user.click(screen.getByRole("button", { name: "Run" }));
    expect(await screen.findByText(/Waiting for warehouse analytics to start/)).toBeInTheDocument();
    await screen.findByRole("table", { name: "Query results" }, { timeout: 4000 });
    expect(computeState().computes.find((c) => c.id === warehouse.id)!.state).toBe("running");
  });

  it("marks a table without SELECT before it runs, runs anyway, and names it when the server refuses", async () => {
    seedWarehouse();
    // Owned by bob, no grant to the caller: listed, but no SELECT.
    seedCatalog("sales", "bob");
    seedSchema("sales", "raw", "bob");
    seedTable("sales", "raw", "orders", "bob");
    warehouseState().next = { error: { error_code: "PERMISSION_DENIED", message: "PERMISSION_DENIED: you do not have SELECT on this table." } };
    const { user } = renderWithProviders(<SqlWorkbench />, { url: URL });
    await ready();
    await typeSql("SELECT * FROM sales.raw.orders");
    expect(await screen.findByText("1 table without access", {}, { timeout: 3000 })).toBeInTheDocument();
    expect(document.querySelector(".cm-lintRange-warning")).toHaveTextContent("sales.raw.orders");
    await user.click(screen.getByRole("button", { name: "Run" }));
    const alert = await screen.findByRole("alert", { name: "Permission denied" });
    expect(await within(alert).findByText("You don't have SELECT on sales.raw.orders")).toBeInTheDocument();
    expect(within(alert).getByText("Ask its owner bob or a catalog admin.")).toBeInTheDocument();
    expect(within(alert).getByRole("link", { name: "Open sales.raw.orders in Catalog explorer" })).toBeInTheDocument();
    // The server's own words stay in a disclosure.
    expect(within(alert).getByText("Server message")).toBeInTheDocument();
    expect(within(alert).getByText("PERMISSION_DENIED: you do not have SELECT on this table.")).not.toBeVisible();
    expect(warehouseState().executes).toHaveLength(1);
  });

  it("marks a table the caller cannot resolve as an error", async () => {
    seedWarehouse();
    renderWithProviders(<SqlWorkbench />, { url: URL });
    await ready();
    await typeSql("SELECT * FROM demo.sales.secret");
    expect(await screen.findByText("1 table without access", {}, { timeout: 3000 })).toBeInTheDocument();
    expect(document.querySelector(".cm-lintRange-error")).toHaveTextContent("demo.sales.secret");
    expect(document.querySelector(".cm-lint-marker-error")).not.toBeNull();
  });

  it("lists only warehouses the caller can use", async () => {
    seedWarehouse({ name: "mine" });
    const other = seedWarehouse({ name: "theirs", owner: "bob" });
    computeState().acls[other.id] = [{ principal: "bob", privileges: ["IS_OWNER"] }];
    const { user } = renderWithProviders(<SqlWorkbench />, { url: URL });
    await ready("mine");
    await user.click(screen.getByRole("combobox", { name: "Warehouse" }));
    expect(await screen.findByRole("option", { name: "mine - running" })).toBeInTheDocument();
    expect(screen.queryByRole("option", { name: /theirs/ })).not.toBeInTheDocument();
    expect(screen.getByRole("option", { name: "Marts (serving engine)" })).toBeInTheDocument();
  });

  it("runs only the selection", async () => {
    seedWarehouse();
    const { user } = renderWithProviders(<SqlWorkbench />, { url: URL });
    await ready();
    await typeSql("SELECT 1; SELECT 2");
    selectSql(10, 18);
    await user.click(await screen.findByRole("button", { name: "Run selection" }));
    await screen.findByRole("table", { name: "Query results" });
    expect(warehouseState().executes[0]!.statement).toBe("SELECT 2");
  });

  it("inserts names from the schema browser at the cursor", async () => {
    seedWarehouse();
    seedCatalog("sales");
    seedSchema("sales", "raw");
    seedTable("sales", "raw", "orders");
    const { user } = renderWithProviders(<SqlWorkbench />, { url: URL });
    await ready();
    await typeSql("SELECT * FROM ");
    await user.click(await screen.findByRole("treeitem", { name: "sales" }));
    await user.click(await screen.findByRole("treeitem", { name: "raw" }));
    await user.click(await screen.findByRole("button", { name: "Insert sales.raw.orders" }));
    expect(sqlText(await findSqlEditor())).toBe("SELECT * FROM sales.raw.orders");
    // The insert put orders under Recent too; the tree's own node is the last one.
    await user.click(screen.getAllByRole("treeitem", { name: "orders" }).at(-1)!);
    expect(await screen.findByRole("button", { name: "Insert region" })).toBeInTheDocument();
  });

  it("keeps query tabs in local storage, never their results", async () => {
    seedWarehouse();
    const { user, unmount } = renderWithProviders(<SqlWorkbench />, { url: URL });
    await ready();
    await typeSql("SELECT 1");
    await user.click(screen.getByRole("button", { name: "Run" }));
    await screen.findByRole("table", { name: "Query results" });
    await user.click(screen.getByRole("button", { name: "New query tab" }));
    expect(screen.getByRole("tab", { name: "Query 2" })).toHaveAttribute("aria-selected", "true");
    await typeSql("SELECT 2");
    unmount();

    const stored = window.localStorage.getItem(`lake:sql-tabs:${db.current.workspaces[0]!.id}`) ?? "";
    expect(stored).toContain("SELECT 2");
    expect(stored).not.toContain("eu");

    const again = renderWithProviders(<SqlWorkbench />, { url: URL });
    expect(sqlText(await findSqlEditor())).toBe("SELECT 2");
    await again.user.click(screen.getByRole("tab", { name: "Query 1" }));
    expect(sqlText(await findSqlEditor())).toBe("SELECT 1");
    await again.user.click(screen.getByRole("button", { name: "Close Query 2" }));
    expect(screen.queryByRole("tab", { name: "Query 2" })).not.toBeInTheDocument();
  });
});

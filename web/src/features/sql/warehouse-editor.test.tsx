import { fireEvent, screen, within } from "@testing-library/react";
import { computeState } from "@/test/msw/fake-compute";
import { db, seedCatalog, seedSchema, seedTable } from "@/test/msw/fake-db";
import { seedWarehouse, warehouseState } from "@/test/msw/fake-warehouse";
import { renderWithProviders } from "@/test/render";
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
    await user.type(screen.getByLabelText("SQL"), "SELECT id, region FROM orders");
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
    await user.type(screen.getByLabelText("SQL"), "SELECT 1");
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
    await user.type(screen.getByLabelText("SQL"), "SELECT 1");
    await user.click(screen.getByRole("button", { name: "Run" }));
    expect(await screen.findByText(/Waiting for warehouse analytics to start/)).toBeInTheDocument();
    await screen.findByRole("table", { name: "Query results" }, { timeout: 4000 });
    expect(computeState().computes.find((c) => c.id === warehouse.id)!.state).toBe("running");
  });

  it("shows a refused table in the spec's words", async () => {
    seedWarehouse();
    warehouseState().next = { error: { error_code: "PERMISSION_DENIED", message: "PERMISSION_DENIED: no SELECT on sales.raw.orders" } };
    const { user } = renderWithProviders(<SqlWorkbench />, { url: URL });
    await ready();
    await user.type(screen.getByLabelText("SQL"), "SELECT * FROM sales.raw.orders");
    await user.click(screen.getByRole("button", { name: "Run" }));
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Permission denied");
    expect(alert).toHaveTextContent("you do not have SELECT on this table.");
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
    const editor = screen.getByLabelText<HTMLTextAreaElement>("SQL");
    await user.type(editor, "SELECT 1; SELECT 2");
    editor.setSelectionRange(10, 18);
    fireEvent.select(editor);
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
    await user.type(screen.getByLabelText("SQL"), "SELECT * FROM ");
    await user.click(await screen.findByRole("treeitem", { name: "sales" }));
    await user.click(await screen.findByRole("treeitem", { name: "raw" }));
    await user.click(await screen.findByRole("button", { name: "Insert sales.raw.orders" }));
    expect(screen.getByLabelText("SQL")).toHaveValue("SELECT * FROM sales.raw.orders");
    // The insert put orders under Recent too; the tree's own node is the last one.
    await user.click(screen.getAllByRole("treeitem", { name: "orders" }).at(-1)!);
    expect(await screen.findByRole("button", { name: "Insert region" })).toBeInTheDocument();
  });

  it("keeps query tabs in local storage, never their results", async () => {
    seedWarehouse();
    const { user, unmount } = renderWithProviders(<SqlWorkbench />, { url: URL });
    await ready();
    await user.type(screen.getByLabelText("SQL"), "SELECT 1");
    await user.click(screen.getByRole("button", { name: "Run" }));
    await screen.findByRole("table", { name: "Query results" });
    await user.click(screen.getByRole("button", { name: "New query tab" }));
    expect(screen.getByRole("tab", { name: "Query 2" })).toHaveAttribute("aria-selected", "true");
    await user.type(screen.getByLabelText("SQL"), "SELECT 2");
    unmount();

    const stored = window.localStorage.getItem(`lake:sql-tabs:${db.current.workspaces[0]!.id}`) ?? "";
    expect(stored).toContain("SELECT 2");
    expect(stored).not.toContain("eu");

    const again = renderWithProviders(<SqlWorkbench />, { url: URL });
    expect(screen.getByLabelText("SQL")).toHaveValue("SELECT 2");
    await again.user.click(screen.getByRole("tab", { name: "Query 1" }));
    expect(screen.getByLabelText("SQL")).toHaveValue("SELECT 1");
    await again.user.click(screen.getByRole("button", { name: "Close Query 2" }));
    expect(screen.queryByRole("tab", { name: "Query 2" })).not.toBeInTheDocument();
  });
});

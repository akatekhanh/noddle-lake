import { screen, within } from "@testing-library/react";
import { db, seedCatalog, seedMart, seedSchema, seedTable } from "@/test/msw/fake-db";
import { gateway } from "@/test/msw/fake-gateway";
import { renderWithProviders } from "@/test/render";
import { SqlWorkbench } from "./sql-workbench";

const URL = "/w/default/sql";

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
  it("queries a mart through the gateway and shows a dense grid", async () => {
    seedMart("orders", "sales.raw.orders");
    serve("orders");
    const { user } = renderWithProviders(<SqlWorkbench />, { url: URL });
    await user.click(await screen.findByRole("button", { name: "orders" }));
    const grid = await screen.findByRole("table", { name: "Query results" });
    expect(screen.getByLabelText("SQL")).toHaveValue("SELECT * FROM orders LIMIT 100");
    expect(within(grid).getByText("NULL")).toHaveClass("italic");
    expect(within(grid).getAllByText("2").find((el) => el.tagName === "TD")).toHaveClass("text-right");
    expect(screen.getByRole("status")).toHaveTextContent("2 rows");
    expect(screen.queryByRole("note")).not.toBeInTheDocument();
    expect(gateway.calls[0]!.token).toBe(db.current.dataTokens[0]);
  });

  it("runs with Ctrl+Enter, reuses the data token and copies TSV", async () => {
    seedMart("orders", "sales.raw.orders");
    serve("orders", true);
    const { user } = renderWithProviders(<SqlWorkbench />, { url: URL });
    const editor = screen.getByLabelText("SQL");
    await user.type(editor, "SELECT id FROM orders");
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
    const { user } = renderWithProviders(<SqlWorkbench />, { url: URL, onUnauthenticated });
    await user.click(await screen.findByRole("button", { name: "orders" }));
    await screen.findByRole("table", { name: "Query results" });
    db.current.dataTokens = ["revoked"];
    await user.click(screen.getByRole("button", { name: "Run" }));
    await screen.findByRole("table", { name: "Query results" });
    expect(gateway.calls.map((c) => c.token)).toEqual(["token-1", "token-1", "token-2"]);
    expect(onUnauthenticated).not.toHaveBeenCalled();
  });

  it("shows gateway errors in business-spec words", async () => {
    seedMart("orders", "sales.raw.orders");
    gateway.force = { status: 403, code: "PERMISSION_DENIED", message: "no SELECT on sales.raw.orders" };
    const { user } = renderWithProviders(<SqlWorkbench />, { url: URL });
    await user.click(await screen.findByRole("button", { name: "orders" }));
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Permission denied");
    expect(alert).toHaveTextContent("you do not have SELECT on this table.");
  });

  it("creates a mart from a table picked in the catalog and tracks its copy job", async () => {
    seedCatalog("sales");
    seedSchema("sales", "raw");
    seedTable("sales", "raw", "orders");
    const { user } = renderWithProviders(<SqlWorkbench />, { url: URL });
    expect(await screen.findByText("No marts")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Create mart" }));
    const dialog = screen.getByRole("dialog", { name: "Create mart" });
    await user.click(within(dialog).getByRole("combobox", { name: "Source catalog" }));
    await user.click(await screen.findByRole("option", { name: "sales" }));
    await user.click(within(dialog).getByRole("combobox", { name: "Source schema" }));
    await user.click(await screen.findByRole("option", { name: "raw" }));
    await user.click(within(dialog).getByRole("combobox", { name: "Source table" }));
    await user.click(await screen.findByRole("option", { name: "orders" }));
    expect(within(dialog).getByLabelText("Mart name")).toHaveValue("orders");
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await screen.findByText("Job queued.")).toBeInTheDocument();
    const mart = await screen.findByRole("button", { name: "orders" });
    const item = mart.closest("li")!;
    expect(await within(item).findByText("Pending")).toBeInTheDocument();
    expect(within(item).getByText("not served yet")).toBeInTheDocument();
    expect(db.current.marts[0]!.source_table).toBe("sales.raw.orders");
  });
});

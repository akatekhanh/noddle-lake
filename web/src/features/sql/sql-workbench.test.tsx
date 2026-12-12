import { screen, within } from "@testing-library/react";
import { db, seedMart } from "@/test/msw/fake-db";
import { gateway } from "@/test/msw/fake-gateway";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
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
  it("opens a mart from the Marts area in a new tab on the serving target and shows a dense grid", async () => {
    seedMart("orders", "sales.raw.orders");
    serve("orders");
    renderWithProviders(<SqlWorkbench />, { url: MART_LINK("orders") });
    const grid = await screen.findByRole("table", { name: "Query results" });
    expect(screen.getByLabelText("SQL")).toHaveValue("select * from orders limit 100");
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
    const { user } = renderWithProviders(<SqlWorkbench />, { url: MART_LINK("orders"), onUnauthenticated });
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
    renderWithProviders(<SqlWorkbench />, { url: MART_LINK("orders") });
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Permission denied");
    expect(alert).toHaveTextContent("you do not have SELECT on this table.");
  });

  it("has no marts pane: the side panel is the catalog tree, and mart names complete on the serving target", async () => {
    // No warehouse: the tab runs over marts.
    seedMart("orders", "sales.raw.orders");
    const { user } = renderWithProviders(<SqlWorkbench />, { url: PATH });
    expect(await screen.findByRole("tree", { name: "Catalog browser" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Create mart" })).not.toBeInTheDocument();
    await user.type(screen.getByLabelText("SQL"), "select * from or");
    expect(await screen.findByRole("option", { name: /^orders/ })).toBeInTheDocument();
  });
});

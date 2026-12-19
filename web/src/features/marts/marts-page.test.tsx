import { screen, within } from "@testing-library/react";
import { db, seedCatalog, seedMart, seedSchema, seedTable } from "@/test/msw/fake-db";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { MartsPage } from "./marts-page";

const PATH = "/w/default/marts";

describe("MartsPage", () => {
  it("lists marts with their served snapshot and opens one in the SQL editor", async () => {
    seedMart("orders", "sales.raw.orders");
    const { user } = renderWithProviders(<MartsPage />, { url: PATH });
    const table = await screen.findByRole("table", { name: "Marts" });
    const row = (await within(table).findByRole("cell", { name: /^orders/ })).closest("tr")!;
    expect(within(row).getByText("from sales.raw.orders")).toBeInTheDocument();
    expect(await within(row).findByText("Succeeded")).toBeInTheDocument();
    await user.click(within(row).getByRole("button", { name: "Query orders in SQL editor" }));
    expect(currentUrl().pathname).toBe("/w/default/sql");
    expect(currentUrl().searchParams.get("mart")).toBe("orders");
  });

  it("shows a mart's details and that its access follows the source table", async () => {
    seedMart("orders", "sales.raw.orders", { snapshot_id: 9, served_snapshot_id: 7 });
    const { user } = renderWithProviders(<MartsPage />, { url: PATH });
    await user.click(await screen.findByRole("cell", { name: /^orders/ }));
    const panel = await screen.findByRole("dialog", { name: "orders" });
    expect(within(panel).getByText("copying 9")).toBeInTheDocument();
    expect(within(panel).getByText(/has no grants of its own/)).toBeInTheDocument();
    expect(within(panel).getByRole("link", { name: "Manage grants on sales.raw.orders" })).toHaveAttribute(
      "href",
      "/w/default/catalog/sales/raw/orders?tab=permissions",
    );
  });

  it("creates a mart from a lake table and tracks its copy job", async () => {
    seedCatalog("sales");
    seedSchema("sales", "raw");
    seedTable("sales", "raw", "orders");
    const { user } = renderWithProviders(<MartsPage />, { url: PATH });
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
    const panel = await screen.findByRole("dialog", { name: "orders" });
    expect(await within(panel).findByText("Pending")).toBeInTheDocument();
    expect(within(panel).getByText("Not served yet")).toBeInTheDocument();
    expect(db.current.marts[0]!.source_table).toBe("sales.raw.orders");
  });
});

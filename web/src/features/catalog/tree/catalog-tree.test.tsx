import { screen, within } from "@testing-library/react";
import { seedCatalog, seedSchema, seedTable } from "@/test/msw/fake-db";
import { renderWithProviders } from "@/test/render";
import { CatalogTree } from "./catalog-tree";

function seed() {
  seedCatalog("sales");
  seedCatalog("hr");
  seedSchema("sales", "raw");
  seedTable("sales", "raw", "orders");
}

describe("CatalogTree", () => {
  it("loads schemas and tables lazily when a node opens", async () => {
    seed();
    const navigate = vi.fn();
    const { user } = renderWithProviders(<CatalogTree selected={{}} navigate={navigate} />);
    const sales = await screen.findByRole("treeitem", { name: "sales" });
    expect(sales).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByRole("treeitem", { name: "raw" })).not.toBeInTheDocument();
    await user.click(sales);
    expect(navigate).toHaveBeenCalledWith("/w/default/catalog/sales");
    expect(await screen.findByRole("treeitem", { name: "raw" })).toBeInTheDocument();
  });

  it("opens the selected path and navigates by keyboard", async () => {
    seed();
    const navigate = vi.fn();
    const { user } = renderWithProviders(<CatalogTree selected={{ catalog: "sales", schema: "raw" }} navigate={navigate} />);
    const raw = await screen.findByRole("treeitem", { name: "raw" });
    expect(raw).toHaveAttribute("aria-selected", "true");
    expect(await screen.findByRole("treeitem", { name: "orders" })).toBeInTheDocument();
    raw.focus();
    // Inside a schema, objects sit in typed folders (open by default).
    await user.keyboard("{ArrowDown}");
    const tables = screen.getByRole("treeitem", { name: "Tables" });
    expect(tables).toHaveFocus();
    expect(tables).toHaveAttribute("aria-expanded", "true");
    await user.keyboard("{ArrowDown}");
    expect(screen.getByRole("treeitem", { name: "orders" })).toHaveFocus();
    await user.keyboard("{Enter}");
    expect(navigate).toHaveBeenCalledWith("/w/default/catalog/sales/raw/orders");
    await user.keyboard("{ArrowLeft}");
    expect(tables).toHaveFocus();
    await user.keyboard("{ArrowLeft}");
    expect(tables).toHaveAttribute("aria-expanded", "false");
    await user.keyboard("{ArrowLeft}");
    expect(raw).toHaveFocus();
    await user.keyboard("{ArrowLeft}");
    expect(raw).toHaveAttribute("aria-expanded", "false");
    // Opening orders put it under Recent, which now leads the tree.
    await user.keyboard("{Home}");
    expect(screen.getAllByRole("treeitem", { name: "orders" })[0]).toHaveFocus();
    expect(screen.getByText("Recent")).toBeInTheDocument();
    await user.keyboard("{End}");
    expect(screen.getByRole("treeitem", { name: "hr" })).toHaveFocus();
  });

  it("filters loaded names", async () => {
    seed();
    const { user } = renderWithProviders(<CatalogTree selected={{}} navigate={() => undefined} />);
    await screen.findByRole("treeitem", { name: "hr" });
    await user.type(screen.getByRole("searchbox", { name: "Filter catalog tree" }), "sal");
    expect(screen.queryByRole("treeitem", { name: "hr" })).not.toBeInTheDocument();
    expect(screen.getByRole("treeitem", { name: "sales" })).toBeInTheDocument();
  });

  it("mutes a browse-only node with a lock and never inserts it in sql mode", async () => {
    seedCatalog("sales", "ann", { browse_only: true });
    seedSchema("sales", "raw");
    const table = seedTable("sales", "raw", "orders");
    table.browse_only = true;
    const insert = vi.fn();
    const { user } = renderWithProviders(<CatalogTree mode="sql" selected={{}} navigate={() => undefined} onInsert={insert} />);
    const sales = await screen.findByRole("treeitem", { name: "sales" });
    expect(sales).toHaveAttribute("data-browse-only", "true");
    expect(sales).toHaveAccessibleDescription(/Browse only - you can see metadata, not data/);
    await user.click(sales);
    await user.click(await screen.findByRole("treeitem", { name: "raw" }));
    const orders = await screen.findByRole("treeitem", { name: "orders" });
    expect(orders).toHaveAttribute("data-browse-only", "true");
    await user.click(within(orders).getByRole("button", { name: /Cannot insert sales\.raw\.orders/ }));
    expect(insert).not.toHaveBeenCalled();
    expect(screen.getByRole("treeitem", { name: "raw" })).not.toHaveAttribute("data-browse-only");
  });
});

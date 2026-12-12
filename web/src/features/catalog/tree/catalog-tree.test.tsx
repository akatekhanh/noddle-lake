import { screen } from "@testing-library/react";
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
    await user.keyboard("{ArrowDown}");
    expect(screen.getByRole("treeitem", { name: "orders" })).toHaveFocus();
    await user.keyboard("{Enter}");
    expect(navigate).toHaveBeenCalledWith("/w/default/catalog/sales/raw/orders");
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
});

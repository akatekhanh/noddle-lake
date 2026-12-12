import { screen, within } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import { db, seedCatalog, seedSchema, seedTable } from "@/test/msw/fake-db";
import { seedModel, seedVolume } from "@/test/msw/fake-uc-objects";
import { server } from "@/test/msw/server";
import { renderWithProviders } from "@/test/render";
import { CatalogTree } from "./catalog-tree";
import { withRecent } from "./recent";
import { catalogKind, tableKind, type TreeNodeInfo } from "./tree-node";

function seed() {
  seedCatalog("system", "ann", { catalog_type: "SYSTEM_CATALOG" });
  seedCatalog("sales");
  seedSchema("sales", "raw");
  seedTable("sales", "raw", "orders");
}

function item(name: string) {
  return screen.getByRole("treeitem", { name });
}

describe("tree node kinds", () => {
  it("maps catalog and table types to node kinds, foreign catalogs included", () => {
    expect(catalogKind(undefined)).toBe("catalog");
    expect(catalogKind("MANAGED_CATALOG")).toBe("catalog");
    expect(catalogKind("SYSTEM_CATALOG")).toBe("system_catalog");
    expect(catalogKind("FOREIGN_CATALOG")).toBe("foreign_catalog");
    expect(tableKind("VIEW")).toBe("view");
    expect(tableKind("MATERIALIZED_VIEW")).toBe("materialized_view");
    expect(tableKind("EXTERNAL")).toBe("table");
  });

  it("keeps recent nodes unique, newest first, capped", () => {
    const node = (n: number): TreeNodeInfo => ({ id: `c:${n}`, kind: "catalog", name: `${n}`, fullName: `${n}` });
    let list: TreeNodeInfo[] = [];
    for (const n of [1, 2, 3, 4, 5, 6, 2]) list = withRecent(list, node(n));
    expect(list.map((n) => n.name)).toEqual(["2", "6", "5", "4", "3"]);
  });
});

describe("CatalogTree (explore)", () => {
  it("lists the system catalog last and muted, with a kind on every node", async () => {
    seed();
    const { user } = renderWithProviders(<CatalogTree navigate={() => undefined} />);
    await screen.findByRole("treeitem", { name: "sales" });
    const names = screen.getAllByRole("treeitem").map((el) => el.getAttribute("aria-label"));
    expect(names).toEqual(["sales", "system"]);
    expect(item("system")).toHaveAttribute("data-kind", "system_catalog");
    expect(item("system")).toHaveClass("text-muted");
    expect(item("sales")).toHaveAttribute("data-kind", "catalog");
    item("sales").focus();
    await user.keyboard("{ArrowRight}");
    expect(await screen.findByRole("treeitem", { name: "raw" })).toHaveAttribute("data-kind", "schema");
  });

  it("shows volumes and models next to tables, each with its own kind", async () => {
    seed();
    seedVolume("sales", "raw", "landing");
    seedModel("sales", "raw", "churn");
    renderWithProviders(<CatalogTree selected={{ catalog: "sales", schema: "raw" }} navigate={() => undefined} />);
    expect(await screen.findByRole("treeitem", { name: "orders" })).toHaveAttribute("data-kind", "table");
    expect(await screen.findByRole("treeitem", { name: "landing" })).toHaveAttribute("data-kind", "volume");
    expect(await screen.findByRole("treeitem", { name: "churn" })).toHaveAttribute("data-kind", "model");
  });

  it("opens a dotted path typed in the filter", async () => {
    seed();
    seedSchema("sales", "gold");
    const { user } = renderWithProviders(<CatalogTree navigate={() => undefined} />);
    await screen.findByRole("treeitem", { name: "sales" });
    await user.type(screen.getByRole("searchbox", { name: "Filter catalog tree" }), "sales.raw.ord");
    expect(await screen.findByRole("treeitem", { name: "orders" })).toBeInTheDocument();
    expect(screen.queryByRole("treeitem", { name: "gold" })).not.toBeInTheDocument();
    expect(screen.queryByRole("treeitem", { name: "system" })).not.toBeInTheDocument();
  });

  it("remembers opened nodes under Recent", async () => {
    seed();
    const navigate = vi.fn();
    const first = renderWithProviders(<CatalogTree navigate={navigate} />);
    await first.user.click(await screen.findByRole("treeitem", { name: "sales" }));
    first.unmount();
    renderWithProviders(<CatalogTree navigate={navigate} />);
    expect(await screen.findByText("Recent")).toBeInTheDocument();
    await screen.findByRole("treeitem", { name: "system" });
    expect(screen.getAllByRole("treeitem", { name: "sales" })).toHaveLength(2);
  });

  it("pages catalogs with Load more and shows a failed level with Retry", async () => {
    for (let i = 0; i < 60; i++) seedCatalog(`c${String(i).padStart(2, "0")}`);
    const all = [...db.current.catalogs];
    server.use(
      http.get("*/api/2.1/unity-catalog/catalogs", ({ request }) => {
        const query = new URL(request.url).searchParams;
        const start = Number(query.get("page_token") ?? 0);
        const max = Number(query.get("max_results") ?? 1000);
        const next = start + max < all.length ? String(start + max) : undefined;
        return HttpResponse.json({ catalogs: all.slice(start, start + max), ...(next ? { next_page_token: next } : {}) });
      }),
    );
    const { user } = renderWithProviders(<CatalogTree navigate={() => undefined} />);
    await screen.findByRole("treeitem", { name: "c00" });
    expect(screen.queryByRole("treeitem", { name: "c59" })).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Load more catalogs" }));
    expect(await screen.findByRole("treeitem", { name: "c59" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Load more catalogs" })).not.toBeInTheDocument();
  });

  it("shows a level that fails to load with Retry", async () => {
    seedCatalog("sales");
    server.use(http.get("*/api/2.1/unity-catalog/schemas", () => HttpResponse.json({ error_code: "INTERNAL_ERROR", message: "boom" }, { status: 500 })));
    renderWithProviders(<CatalogTree selected={{ catalog: "sales" }} navigate={() => undefined} />);
    expect(await screen.findByText("Could not load")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Retry" })).toBeInTheDocument();
  });
});

describe("CatalogTree (sql)", () => {
  it("lists columns with their type under a table, inserts names and copies full names", async () => {
    seed();
    const onInsert = vi.fn();
    const { user } = renderWithProviders(<CatalogTree mode="sql" navigate={() => undefined} onInsert={onInsert} />);
    await user.click(await screen.findByRole("treeitem", { name: "sales" }));
    await user.click(await screen.findByRole("treeitem", { name: "raw" }));
    const orders = await screen.findByRole("treeitem", { name: "orders" });
    expect(orders).toHaveAttribute("aria-expanded", "false");
    await user.click(orders);
    const region = await screen.findByRole("treeitem", { name: "region" });
    expect(within(region).getByText("string")).toHaveClass("text-muted");
    await user.click(region);
    expect(onInsert).toHaveBeenLastCalledWith("region");
    await user.click(within(orders).getByRole("button", { name: "Insert sales.raw.orders" }));
    expect(onInsert).toHaveBeenLastCalledWith("sales.raw.orders");
    orders.focus();
    await user.keyboard("{Shift>}{Enter}{/Shift}");
    expect(onInsert).toHaveBeenCalledTimes(3);
    await user.click(within(orders).getByRole("button", { name: "Copy sales.raw.orders" }));
    expect(await navigator.clipboard.readText()).toBe("sales.raw.orders");
    expect(orders).toHaveAttribute("aria-selected", "true");
  });

  it("opens a node in the Catalog explorer", async () => {
    seed();
    const navigate = vi.fn();
    const { user } = renderWithProviders(<CatalogTree mode="sql" navigate={navigate} onInsert={() => undefined} />);
    const sales = await screen.findByRole("treeitem", { name: "sales" });
    await user.click(within(sales).getByRole("button", { name: "Open sales in Catalog explorer" }));
    expect(navigate).toHaveBeenCalledWith("/w/default/catalog/sales");
  });
});

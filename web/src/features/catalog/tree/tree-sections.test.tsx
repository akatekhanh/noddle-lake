import { screen, within } from "@testing-library/react";
import { seedCatalog, seedSchema, seedTable } from "@/test/msw/fake-db";
import { seedVolume } from "@/test/msw/fake-uc-objects";
import { renderWithProviders } from "@/test/render";
import { CatalogTree } from "./catalog-tree";
import { catalogNodeKind } from "./tree-node";
import { sectionOf } from "./tree-prefs";
import { loadedHits } from "./tree-search";

const names = () => screen.getAllByRole("treeitem").map((el) => el.getAttribute("aria-label"));
const heading = (label: RegExp) => screen.getByRole("button", { name: label });

function seedMany() {
  seedCatalog("demo");
  seedSchema("demo", "sales");
  const orders = seedTable("demo", "sales", "orders");
  Object.assign(seedTable("demo", "sales", "orders_v"), { table_type: "VIEW" });
  seedVolume("demo", "sales", "landing");
  seedCatalog("system", "ann", { catalog_type: "SYSTEM_CATALOG" });
  seedCatalog("pg_mirror", "ann", { catalog_type: "FOREIGN_CATALOG", connection_name: "pg" });
  for (let i = 0; i < 7; i++) seedCatalog(`oltp_rv_${i}`, "system", { catalog_type: "FOREIGN_CATALOG", database_instance_id: crypto.randomUUID() });
  return orders;
}

describe("catalog kinds and sections", () => {
  it("tells database instance catalogs from foreign ones", () => {
    expect(catalogNodeKind({ catalog_type: "FOREIGN_CATALOG", connection_name: "pg" })).toBe("foreign_catalog");
    expect(catalogNodeKind({ catalog_type: "FOREIGN_CATALOG", database_instance_id: "x" })).toBe("database");
    expect(catalogNodeKind({ catalog_type: "FOREIGN_CATALOG" })).toBe("database");
    expect(sectionOf({ catalog_type: "MANAGED_CATALOG" })).toBe("lakehouse");
    expect(sectionOf({ catalog_type: "SYSTEM_CATALOG" })).toBe("system");
  });

  it("finds loaded matches below collapsed nodes from the query cache", () => {
    const pages = (names: string[]) => ({ pages: [{ items: names.map((name) => ({ name })) }], pageParams: [undefined] });
    const hits = loadedHits(
      [
        [["catalog", "demo", "schemas", "pages"], pages(["sales", "ml"])],
        [["catalog", "demo", "schema", "sales", "tables", "pages"], pages(["orders"])],
        [["catalog", "demo", "schema", "ml", "model"], [{ name: "churn_orders" }]],
        [["catalog", "other", "schemas", "pages"], pages(["raw"])],
      ],
      "orders",
    );
    expect([...hits.catalogs]).toEqual(["demo"]);
    expect([...hits.schemas].sort()).toEqual(["demo.ml", "demo.sales"]);
    expect(loadedHits([], "demo.sales").catalogs.size).toBe(0);
  });
});

describe("CatalogTree sections", () => {
  it("groups catalogs into Lakehouse, Databases (folded when many), Foreign and System", async () => {
    seedMany();
    const { user } = renderWithProviders(<CatalogTree navigate={() => undefined} />);
    await screen.findByRole("treeitem", { name: "demo" });
    expect(names()).toEqual(["demo", "pg_mirror", "system"]);
    expect(heading(/Lakehouse/)).toHaveAttribute("aria-expanded", "true");
    const databases = heading(/Databases/);
    expect(databases).toHaveAttribute("aria-expanded", "false");
    expect(databases).toHaveTextContent("7");
    await user.click(databases);
    expect(screen.getByRole("treeitem", { name: "oltp_rv_0" })).toHaveAttribute("data-kind", "database");
    expect(screen.getByRole("treeitem", { name: "pg_mirror" })).toHaveAttribute("data-kind", "foreign_catalog");
    // The choice is remembered.
    expect(window.localStorage.getItem("lake.catalog-tree.sections.explore")).toContain('"databases":false');
  });

  it("pins a catalog on top from its menu, and unpins it", async () => {
    seedMany();
    const { user } = renderWithProviders(<CatalogTree navigate={() => undefined} />);
    const system = await screen.findByRole("treeitem", { name: "system" });
    await user.click(within(system).getByRole("button", { name: "More actions for system" }));
    await user.click(await screen.findByRole("menuitem", { name: "Pin to top" }));
    expect(heading(/Pinned/)).toBeInTheDocument();
    expect(names()[0]).toBe("system");
    expect(names().filter((n) => n === "system")).toHaveLength(1);
    await user.click(within(screen.getByRole("treeitem", { name: "system" })).getByRole("button", { name: "More actions for system" }));
    await user.click(await screen.findByRole("menuitem", { name: "Unpin" }));
    expect(screen.queryByRole("button", { name: /Pinned/ })).not.toBeInTheDocument();
  });

  it("groups a schema's objects in typed folders with counts", async () => {
    seedMany();
    renderWithProviders(<CatalogTree selected={{ catalog: "demo", schema: "sales" }} navigate={() => undefined} />);
    const tables = await screen.findByRole("treeitem", { name: "Tables" });
    expect(tables).toHaveAttribute("data-kind", "folder");
    expect(tables).toHaveTextContent("1");
    expect(await screen.findByRole("treeitem", { name: "Views" })).toBeInTheDocument();
    expect(await screen.findByRole("treeitem", { name: "Volumes" })).toBeInTheDocument();
    expect(screen.queryByRole("treeitem", { name: "Functions" })).not.toBeInTheDocument();
    expect(screen.getByRole("treeitem", { name: "orders_v" })).toHaveAttribute("data-kind", "view");
    expect(screen.getByRole("treeitem", { name: "orders_v" })).toHaveAttribute("aria-level", "4");
  });

  it("searches loaded nodes inside collapsed catalogs, shows their path, and has an empty state", async () => {
    seedMany();
    const { user } = renderWithProviders(<CatalogTree navigate={() => undefined} />);
    const demo = await screen.findByRole("treeitem", { name: "demo" });
    // Load demo's contents, then fold it away again.
    demo.focus();
    await user.keyboard("{ArrowRight}");
    await user.click(await screen.findByRole("treeitem", { name: "sales" }));
    await screen.findByRole("treeitem", { name: "orders" });
    demo.focus();
    await user.keyboard("{ArrowLeft}");
    expect(screen.queryByRole("treeitem", { name: "orders" })).not.toBeInTheDocument();

    const box = screen.getByRole("searchbox", { name: "Filter catalog tree" });
    await user.type(box, "orders_v");
    const view = await screen.findByRole("treeitem", { name: "orders_v" });
    expect(within(view).getByText("demo.sales")).toBeInTheDocument();
    expect(screen.queryByRole("treeitem", { name: "orders" })).not.toBeInTheDocument();
    expect(screen.queryByRole("treeitem", { name: "system" })).not.toBeInTheDocument();

    await user.clear(box);
    await user.type(box, "nothing-like-it");
    expect(await screen.findByText("No matches")).toBeInTheDocument();
    await user.click(screen.getAllByRole("button", { name: "Clear filter" }).at(-1)!);
    expect(box).toHaveValue("");
  });
});

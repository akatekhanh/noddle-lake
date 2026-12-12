import { screen, within } from "@testing-library/react";
import { contract } from "@/generated/contract";
import { db } from "@/test/msw/fake-db";
import { caller } from "@/test/msw/fake-metastore";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { WORKSPACE_AREAS } from "./areas";
import { PlannedAreaPage } from "./planned-area-page";
import { PLANNED_AREAS, productAreaIds, productsOfPath } from "./products";
import { WorkspaceShell } from "./workspace-shell";

const KEY = "lake.product.-.root.default";

function render(url: string) {
  return renderWithProviders(<WorkspaceShell workspace="default">area body</WorkspaceShell>, { url, workspace: null, principal: "root" });
}

/** Labels of the desktop sidebar's links. */
function navLabels() {
  const sidebar = screen.getByRole("complementary", { name: "Sidebar" });
  return within(sidebar)
    .getAllByRole("link")
    .map((link) => link.textContent);
}

describe("product registry", () => {
  it("has a route for every area of every product in the contract", () => {
    const known = new Set([...WORKSPACE_AREAS, ...PLANNED_AREAS].map((a) => a.id));
    const workspace = contract.consoles.find((c) => c.id === "workspace")!;
    for (const ids of Object.values(workspace.products as Record<string, readonly string[]>)) {
      for (const id of ids) expect(known.has(id), id).toBe(true);
    }
  });

  it("shares the catalog, compute and settings between the products", () => {
    for (const id of ["catalog", "compute", "settings"]) {
      expect(productAreaIds("lakehouse")).toContain(id);
      expect(productAreaIds("ai")).toContain(id);
    }
    expect(productsOfPath("/w/default/models")).toEqual(["ai"]);
    expect(productsOfPath("/w/default/jobs/123")).toEqual(["lakehouse"]);
    expect(productsOfPath("/w/default/catalog/main")).toEqual(["lakehouse", "ai"]);
  });
});

describe("product switcher", () => {
  beforeEach(() => {
    caller.principal = "root";
  });

  it("is hidden when the workspace has one product, and the nav is the lakehouse's", async () => {
    db.current.products = ["lakehouse"];
    render("/w/default/catalog");
    expect(await screen.findByText("area body")).toBeInTheDocument();
    expect(screen.queryByRole("group", { name: "Product" })).not.toBeInTheDocument();
    expect(navLabels()).toEqual(expect.arrayContaining(["Catalog", "Jobs", "SQL", "Databases", "Compute", "Settings"]));
    expect(navLabels()).not.toContain("Models");
  });

  it("switches the nav to the AI product and remembers it per user and workspace", async () => {
    db.current.products = ["lakehouse", "ai"];
    const { user } = render("/w/default/catalog");
    const group = (await screen.findAllByRole("group", { name: "Product" }))[0]!;
    expect(within(group).getByRole("button", { name: "Lakehouse" })).toHaveAttribute("aria-pressed", "true");
    await user.click(within(group).getByRole("button", { name: "AI" }));
    expect(within(group).getByRole("button", { name: "AI" })).toHaveAttribute("aria-pressed", "true");
    expect(navLabels()).toEqual(expect.arrayContaining(["Catalog", "Models", "Model serving", "AI gateway", "Vector search", "Feature tables", "Playground", "Compute", "Settings"]));
    expect(navLabels()).not.toContain("Jobs");
    expect(window.localStorage.getItem(KEY)).toBe("ai");
    // The catalog is in both products, so the page stays.
    expect(currentUrl().pathname).toBe("/w/default/catalog");
  });

  it("opens the product's home when the current area is not in it", async () => {
    db.current.products = ["lakehouse", "ai"];
    const { user } = render("/w/default/jobs");
    const group = (await screen.findAllByRole("group", { name: "Product" }))[0]!;
    await user.click(within(group).getByRole("button", { name: "AI" }));
    expect(currentUrl().pathname).toBe("/w/default/catalog");
    // The jobs page must not write Lakehouse back before the navigation lands.
    expect(window.localStorage.getItem(KEY)).toBe("ai");
    expect(within(group).getByRole("button", { name: "AI" })).toHaveAttribute("aria-pressed", "true");
  });

  it("restores the remembered product", async () => {
    db.current.products = ["lakehouse", "ai"];
    window.localStorage.setItem(KEY, "ai");
    render("/w/default/catalog");
    const group = (await screen.findAllByRole("group", { name: "Product" }))[0]!;
    expect(within(group).getByRole("button", { name: "AI" })).toHaveAttribute("aria-pressed", "true");
    expect(navLabels()).toContain("Models");
  });

  it("switches the product when a deep link opens an area of the other one", async () => {
    db.current.products = ["lakehouse", "ai"];
    window.localStorage.setItem(KEY, "ai");
    render("/w/default/jobs/42");
    const group = (await screen.findAllByRole("group", { name: "Product" }))[0]!;
    expect(within(group).getByRole("button", { name: "Lakehouse" })).toHaveAttribute("aria-pressed", "true");
    expect(navLabels()).toContain("Jobs");
    expect(window.localStorage.getItem(KEY)).toBe("lakehouse");
  });

  it("shows both products when /me does not list them (pre-phase-5 servers)", async () => {
    render("/w/default/catalog");
    const group = (await screen.findAllByRole("group", { name: "Product" }))[0]!;
    expect(within(group).getByRole("button", { name: "AI" })).toBeInTheDocument();
  });

  it("says so when the area belongs to a product the workspace does not have", async () => {
    db.current.products = ["lakehouse"];
    render("/w/default/models");
    expect(await screen.findByText("The AI platform is not enabled for this workspace")).toBeInTheDocument();
    expect(screen.queryByText("area body")).not.toBeInTheDocument();
  });
});

describe("planned areas", () => {
  it("say what they will hold and when they arrive, with no data", () => {
    renderWithProviders(<PlannedAreaPage id="insights" />, { url: "/w/default/insights" });
    expect(screen.getByRole("heading", { name: "Query insights", level: 1 })).toBeInTheDocument();
    expect(screen.getByText("Query insights arrives with a later phase of the lakehouse platform")).toBeInTheDocument();
    expect(screen.queryByRole("table")).not.toBeInTheDocument();
    expect(screen.queryByRole("button")).not.toBeInTheDocument();
  });
});

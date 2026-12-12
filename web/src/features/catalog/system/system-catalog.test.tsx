import { screen, within } from "@testing-library/react";
import { db, seedCatalog, seedSchema, seedTable } from "@/test/msw/fake-db";
import { renderWithProviders } from "@/test/render";
import { CatalogDetail } from "../catalog/catalog-detail";
import { CatalogsOverview } from "../overview/catalogs-overview";
import { TableDetail } from "../table/table-detail";
import { privilegesFor } from "@/features/permissions/privileges";
import { SYSTEM_GRANTABLE, systemReadOnlyText } from "./system-catalog";

// ann owns the seeded system catalog here so she effectively holds every
// privilege: the explorer must still hide what the server refuses.
function seedSystem() {
  seedCatalog("system", "ann", { catalog_type: "SYSTEM_CATALOG" });
  seedSchema("system", "access", "ann");
  seedTable("system", "access", "audit", "ann");
}

describe("system catalog in the explorer", () => {
  it("uses the business-spec copy without its error code", () => {
    expect(systemReadOnlyText()).toBe("The system catalog is read-only.");
  });

  it("marks the system catalog in the overview", async () => {
    seedSystem();
    seedCatalog("sales");
    renderWithProviders(<CatalogsOverview />, { url: "/w/default/catalog" });
    const row = await screen.findByRole("row", { name: /system/ });
    expect(within(row).getByText("System")).toBeInTheDocument();
    expect(within(screen.getByRole("row", { name: /sales/ })).queryByText("System")).not.toBeInTheDocument();
  });

  it("shows a read-only catalog with no create schema, isolation or binding controls", async () => {
    seedSystem();
    renderWithProviders(<CatalogDetail catalog="system" />, { url: "/w/default/catalog/system?tab=workspaces" });
    expect(await screen.findByRole("note")).toHaveTextContent("The system catalog is read-only.");
    expect(screen.getByText("System")).toBeInTheDocument();
    expect(await screen.findByText("No bindings")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Create schema" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Isolate" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Bind workspace" })).not.toBeInTheDocument();
  });

  it("offers only the grantable privileges in the grant dialog", async () => {
    seedSystem();
    const { user } = renderWithProviders(<CatalogDetail catalog="system" />, { url: "/w/default/catalog/system?tab=permissions" });
    await screen.findByRole("note");
    await user.click(await screen.findByRole("button", { name: "Grant" }));
    const dialog = screen.getByRole("dialog", { name: "Grant privileges" });
    const offered = within(dialog)
      .getAllByRole("checkbox")
      .map((box) => box.closest("label")!.textContent);
    const expected = privilegesFor("catalog")
      .map((rule) => rule.name)
      .filter((name) => SYSTEM_GRANTABLE.includes(name));
    expect(offered).toEqual(expected);
    expect(offered).toEqual(expect.arrayContaining(["USE CATALOG", "USE SCHEMA", "SELECT", "EXTERNAL USE SCHEMA"]));
    expect(within(dialog).queryByLabelText("MODIFY")).not.toBeInTheDocument();
    expect(within(dialog).queryByLabelText("MANAGE")).not.toBeInTheDocument();
    expect(within(dialog).queryByLabelText("ALL PRIVILEGES")).not.toBeInTheDocument();
    expect(within(dialog).queryByLabelText("CREATE SCHEMA")).not.toBeInTheDocument();
  });

  it("shows no policy editor on a system table", async () => {
    seedSystem();
    renderWithProviders(<TableDetail catalog="system" schema="access" table="audit" />, { url: "/w/default/catalog/system/access/audit?tab=policies" });
    expect(await screen.findByText("No policies on system tables")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Add row filter" })).not.toBeInTheDocument();
    expect(db.current.requests.some((r) => r.path.includes("/policies"))).toBe(false);
  });
});

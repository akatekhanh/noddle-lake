import type { QueryClient } from "@tanstack/react-query";
import { screen, waitFor, within } from "@testing-library/react";
import { permissionKeys } from "@/features/permissions/queries";
import { db, seedCatalog, seedSchema } from "@/test/msw/fake-db";
import { server } from "@/test/msw/server";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { CatalogDetail } from "./catalog-detail";

/** The force query parameter of every deleteCatalog call, in order. */
function recordDeletes(): (string | null)[] {
  const forces: (string | null)[] = [];
  server.events.on("request:start", ({ request }) => {
    const url = new URL(request.url);
    if (request.method === "DELETE" && url.pathname.includes("/unity-catalog/catalogs/")) forces.push(url.searchParams.get("force"));
  });
  return forces;
}

afterEach(() => server.events.removeAllListeners());

/** Waits until the caller's effective privileges on the catalog have loaded, so a hidden button means "not offered". */
async function effectiveLoaded(client: QueryClient, catalog: string) {
  await waitFor(() => expect(client.getQueryState(permissionKeys.effective("catalog", catalog, ""))?.status).toBe("success"));
}

describe("DeleteCatalogDialog", () => {
  it("enables delete only for the exact name and passes force through", async () => {
    seedCatalog("sales", "ann");
    seedSchema("sales", "raw", "ann");
    const forces = recordDeletes();
    const { user } = renderWithProviders(<CatalogDetail catalog="sales" />, { url: "/w/default/catalog/sales" });
    await user.click(await screen.findByRole("button", { name: "Delete catalog" }));
    const dialog = screen.getByRole("dialog", { name: "Delete catalog" });
    expect(within(dialog).getByText(/Data files in storage are not deleted/)).toBeInTheDocument();
    const confirm = within(dialog).getByRole("button", { name: "Delete catalog" });
    expect(confirm).toBeDisabled();

    const nameInput = within(dialog).getByLabelText("Type sales to confirm");
    await user.type(nameInput, "Sales");
    expect(confirm).toBeDisabled();
    await user.clear(nameInput);
    await user.type(nameInput, "sales");
    expect(confirm).toBeEnabled();

    // Not empty and no force: the server refuses and the dialog shows why.
    await user.click(confirm);
    expect(await within(dialog).findByRole("alert")).toHaveTextContent("not empty");
    expect(db.current.catalogs.map((c) => c.name)).toEqual(["sales"]);

    await user.click(within(dialog).getByLabelText("Also drop its schemas, tables, volumes, functions and models"));
    await user.click(confirm);
    expect(await screen.findByText("Catalog sales deleted.")).toBeInTheDocument();
    expect(forces).toEqual(["false", "true"]);
    expect(db.current.catalogs).toEqual([]);
    expect(db.current.schemas).toEqual([]);
    expect(currentUrl().pathname).toBe("/w/default/catalog");
  });

  it("drops a foreign catalog without a force option", async () => {
    seedCatalog("pg_sales", "ann", { catalog_type: "FOREIGN_CATALOG", connection_name: "pg", options: { database: "sales" } });
    seedSchema("pg_sales", "public", "ann");
    const forces = recordDeletes();
    const { user } = renderWithProviders(<CatalogDetail catalog="pg_sales" />, { url: "/w/default/catalog/pg_sales" });
    await user.click(await screen.findByRole("button", { name: "Delete catalog" }));
    const dialog = screen.getByRole("dialog", { name: "Delete catalog" });
    expect(within(dialog).queryByRole("checkbox")).not.toBeInTheDocument();
    expect(within(dialog).queryByText(/Data files in storage/)).not.toBeInTheDocument();
    await user.type(within(dialog).getByLabelText("Type pg_sales to confirm"), "pg_sales");
    await user.click(within(dialog).getByRole("button", { name: "Delete catalog" }));
    expect(await screen.findByText("Catalog pg_sales deleted.")).toBeInTheDocument();
    expect(forces).toEqual(["false"]);
    expect(db.current.catalogs).toEqual([]);
  });

  it.each([
    ["the system catalog", "system", { catalog_type: "SYSTEM_CATALOG" as const }],
    ["a database instance's catalog", "oltp_orders", { catalog_type: "FOREIGN_CATALOG" as const, options: { database: "orders" } }],
  ])("is not offered on %s, even to its owner", async (_label, name, extra) => {
    seedCatalog(name, "ann", extra);
    const { client } = renderWithProviders(<CatalogDetail catalog={name} />, { url: `/w/default/catalog/${name}` });
    await effectiveLoaded(client, name);
    expect((await screen.findAllByText("ann")).length).toBeGreaterThan(0);
    expect(screen.queryByRole("button", { name: "Delete catalog" })).not.toBeInTheDocument();
  });

  it("is disabled without MANAGE, naming the privilege and the owner to ask", async () => {
    seedCatalog("hr", "carl");
    const { client } = renderWithProviders(<CatalogDetail catalog="hr" />, { url: "/w/default/catalog/hr" });
    await effectiveLoaded(client, "hr");
    expect((await screen.findAllByText("carl")).length).toBeGreaterThan(0);
    expect(screen.getByRole("button", { name: "Delete catalog" })).toBeDisabled();
    expect(screen.getByText("Needs MANAGE on catalog hr. Ask its owner carl or a metastore admin.")).toBeInTheDocument();
  });
});

import { screen, waitFor, within } from "@testing-library/react";
import { db, seedCatalog, testMetastore } from "@/test/msw/fake-db";
import { caller } from "@/test/msw/fake-metastore";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { CatalogsOverview } from "./catalogs-overview";

const METASTORE = testMetastore().metastore_id;
const grantCreateCatalog = () => {
  db.current.grants[`metastore:${METASTORE}`] = [{ principal: "ann", privileges: ["CREATE CATALOG"] }];
};

describe("CatalogsOverview", () => {
  it("lists catalogs with flag chips and filters them", async () => {
    seedCatalog("sales", "ann", { comment: "Revenue", isolation_mode: "ISOLATED" });
    seedCatalog("hr");
    const { user } = renderWithProviders(<CatalogsOverview />, { url: "/w/default/catalog" });
    expect(await screen.findByText("sales")).toBeInTheDocument();
    expect(screen.getByText("isolated")).toBeInTheDocument();
    await user.type(screen.getByRole("searchbox", { name: "Filter catalogs" }), "zzz");
    expect(await screen.findByText("No matches")).toBeInTheDocument();
    expect(currentUrl().searchParams.get("q")).toBe("zzz");
  });

  it("creates a catalog and opens it", async () => {
    grantCreateCatalog();
    const { user } = renderWithProviders(<CatalogsOverview />, { url: "/w/default/catalog" });
    expect(await screen.findByText("No catalogs yet")).toBeInTheDocument();
    await user.click(screen.getAllByRole("button", { name: "Create catalog" })[0]!);
    await user.click(screen.getByRole("button", { name: "Create" }));
    expect(screen.getByText("Enter a catalog name.")).toBeInTheDocument();
    await user.type(screen.getByLabelText("Name"), "finance");
    await user.click(screen.getByRole("button", { name: "Create" }));
    expect(await screen.findByText("Catalog finance created.")).toBeInTheDocument();
    expect(currentUrl().pathname).toBe("/w/default/catalog/finance");
  });

  it("shows an already-exists error inline", async () => {
    seedCatalog("sales");
    grantCreateCatalog();
    const { user } = renderWithProviders(<CatalogsOverview />, { url: "/w/default/catalog" });
    await waitFor(() => expect(screen.getByRole("button", { name: "Create catalog" })).toBeEnabled());
    await user.click(screen.getByRole("button", { name: "Create catalog" }));
    await user.type(screen.getByLabelText("Name"), "sales");
    await user.click(screen.getByRole("button", { name: "Create" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Already exists");
  });

  it("disables Create catalog for a caller without CREATE CATALOG and says whom to ask", async () => {
    renderWithProviders(<CatalogsOverview />, { url: "/w/default/catalog" });
    expect(await screen.findByText("Ask a metastore admin to grant CREATE CATALOG.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Create catalog" })).toBeDisabled();
  });

  it("names the metastore admin to an account admin who lacks it", async () => {
    caller.principal = "root";
    db.current.metastores[0]!.owner = "data-admins";
    renderWithProviders(<CatalogsOverview />, { url: "/w/default/catalog", principal: "root" });
    expect(await screen.findByText("Ask a metastore admin (data-admins) to grant CREATE CATALOG.")).toBeInTheDocument();
  });

  it("lets the metastore admin grant metastore privileges from the strip", async () => {
    caller.principal = "root";
    const { user } = renderWithProviders(<CatalogsOverview />, { url: "/w/default/catalog", principal: "root" });
    const header = await screen.findByRole("region", { name: "Metastore" });
    await user.click(await within(header).findByRole("button", { name: "Metastore permissions" }));
    const panel = await screen.findByRole("dialog", { name: "Metastore permissions" });
    expect(within(panel).getByText(/holds every privilege on this metastore/)).toBeInTheDocument();
    await user.click(await within(panel).findByRole("button", { name: "Grant" }));
    expect(await screen.findByRole("dialog", { name: "Grant privileges" })).toBeInTheDocument();
  });

  it("offers no metastore permissions to a member who is not its admin", async () => {
    renderWithProviders(<CatalogsOverview />, { url: "/w/default/catalog" });
    await screen.findByText("Ask a metastore admin to grant CREATE CATALOG.");
    expect(screen.queryByRole("button", { name: "Metastore permissions" })).not.toBeInTheDocument();
  });
});

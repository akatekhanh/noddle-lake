import { screen, waitFor, within } from "@testing-library/react";
import { http } from "msw";
import { server } from "@/test/msw/server";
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
    await waitFor(() => expect(screen.getAllByRole("button", { name: "Create catalog" })[0]).toBeEnabled());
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

  it("keeps Create catalog disabled while the permission check runs, then settles", async () => {
    grantCreateCatalog();
    // Hold the caller's effective permissions on the metastore until released; then the fake answers.
    let release!: () => void;
    const held = new Promise<void>((resolve) => (release = resolve));
    server.use(http.get("*/api/2.1/unity-catalog/effective-permissions/metastore/:id", () => held.then(() => undefined)));
    seedCatalog("sales");
    const { user } = renderWithProviders(<CatalogsOverview />, { url: "/w/default/catalog" });
    expect(await screen.findByText("sales")).toBeInTheDocument();
    for (const name of ["Create catalog", "Create foreign catalog"]) {
      const button = screen.getByRole("button", { name });
      expect(button).toBeDisabled();
      expect(button).toHaveAccessibleDescription("Checking your access...");
    }
    // Checking claims no denial, and the "n" shortcut does not open the dialog yet.
    expect(screen.queryByText(/grant CREATE CATALOG/)).not.toBeInTheDocument();
    expect(screen.queryByText(/Needs CREATE CATALOG/)).not.toBeInTheDocument();
    await user.keyboard("n");
    expect(screen.queryByRole("dialog", { name: "Create catalog" })).not.toBeInTheDocument();

    release();
    await waitFor(() => expect(screen.getByRole("button", { name: "Create catalog" })).toBeEnabled());
    expect(screen.getByRole("button", { name: "Create foreign catalog" })).toBeEnabled();
    expect(screen.queryByText("Checking your access...")).not.toBeInTheDocument();
  });

  it("settles on disabled with the reason when the check says no", async () => {
    let release!: () => void;
    const held = new Promise<void>((resolve) => (release = resolve));
    server.use(http.get("*/api/2.1/unity-catalog/effective-permissions/metastore/:id", () => held.then(() => undefined)));
    renderWithProviders(<CatalogsOverview />, { url: "/w/default/catalog" });
    expect(await screen.findByText("No catalogs yet")).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: "Create catalog" })[0]).toHaveAccessibleDescription("Checking your access...");
    release();
    expect(await screen.findByText("Ask a metastore admin to grant CREATE CATALOG.")).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: "Create catalog" })[0]).toHaveAccessibleDescription(/^Needs CREATE CATALOG on the metastore\./);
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

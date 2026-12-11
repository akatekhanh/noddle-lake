import { screen } from "@testing-library/react";
import { seedCatalog } from "@/test/msw/fake-db";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { CatalogsOverview } from "./catalogs-overview";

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
    const { user } = renderWithProviders(<CatalogsOverview />, { url: "/w/default/catalog" });
    await user.click(await screen.findByRole("button", { name: "Create catalog" }));
    await user.type(screen.getByLabelText("Name"), "sales");
    await user.click(screen.getByRole("button", { name: "Create" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Already exists");
  });
});

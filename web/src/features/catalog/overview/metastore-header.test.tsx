import { screen, within } from "@testing-library/react";
import { caller } from "@/test/msw/fake-metastore";
import { renderWithProviders } from "@/test/render";
import { CatalogsOverview } from "./catalogs-overview";

describe("Metastore header at the catalog root", () => {
  it("shows the metastore's name to a member, with no account-console link", async () => {
    renderWithProviders(<CatalogsOverview />, { url: "/w/default/catalog" });
    const header = await screen.findByRole("region", { name: "Metastore" });
    expect(within(header).getByText("dev-metastore")).toBeInTheDocument();
    expect(within(header).queryByRole("link")).not.toBeInTheDocument();
    expect(within(header).queryByText(/Admin/)).not.toBeInTheDocument();
  });

  it("adds region, admin and a link to the account console for account admins", async () => {
    caller.principal = "root";
    renderWithProviders(<CatalogsOverview />, { url: "/w/default/catalog", principal: "root" });
    const header = await screen.findByRole("region", { name: "Metastore" });
    expect(await within(header).findByText("local")).toBeInTheDocument();
    expect(within(header).getByText("root")).toBeInTheDocument();
    expect(within(header).getByRole("link", { name: "Manage in account console" })).toHaveAttribute(
      "href",
      "/account/catalog/00000000-0000-4000-8000-0000000000e1",
    );
  });
});

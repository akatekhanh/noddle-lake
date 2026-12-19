import { screen, within } from "@testing-library/react";
import { caller } from "@/test/msw/fake-metastore";
import { server } from "@/test/msw/server";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { newDefinition } from "../model";
import { dashboardStore, fakeDashboardHandlers, resetDashboards, seedDashboard } from "../testing/fake-dashboards";
import { DashboardsPage } from "./dashboards-page";

describe("DashboardsPage", () => {
  beforeEach(() => {
    resetDashboards();
    server.use(...fakeDashboardHandlers);
  });

  it("lists only dashboards the caller may view, with their published state and level", async () => {
    seedDashboard(newDefinition("Revenue"), { owner: "ann" });
    seedDashboard(newDefinition("Shared ops"), { owner: "zed", acl: { ann: "CAN_VIEW" }, published: { definition: newDefinition("Shared ops"), published_at: 1_700_000_000_000, published_by: "zed" } });
    seedDashboard(newDefinition("Private"), { owner: "zed" });
    caller.principal = "ann";
    renderWithProviders(<DashboardsPage />, { url: "/w/default/dashboards" });
    const table = await screen.findByRole("table", { name: "Dashboards" });
    expect(await within(table).findByText("Revenue")).toBeInTheDocument();
    expect(within(table).getByText("Shared ops")).toBeInTheDocument();
    expect(within(table).queryByText("Private")).not.toBeInTheDocument();
    expect(within(table).getByText("Draft only")).toBeInTheDocument();
  });

  it("creates a draft and opens it in the editor", async () => {
    const { user } = renderWithProviders(<DashboardsPage />, { url: "/w/default/dashboards" });
    await user.click(await screen.findByRole("button", { name: "New dashboard" }));
    await vi.waitFor(() => expect(dashboardStore.items).toHaveLength(1));
    const id = dashboardStore.items[0]!.id;
    await vi.waitFor(() => expect(currentUrl().pathname).toBe(`/w/default/dashboards/${id}/edit`));
  });
});

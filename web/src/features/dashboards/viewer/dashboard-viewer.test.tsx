import { screen, within } from "@testing-library/react";
import { computeState } from "@/test/msw/fake-compute";
import { caller } from "@/test/msw/fake-metastore";
import { seedWarehouse, warehouseState } from "@/test/msw/fake-warehouse";
import { server } from "@/test/msw/server";
import { renderWithProviders } from "@/test/render";
import type { Definition } from "../api";
import { fakeDashboardHandlers, resetDashboards, seedDashboard } from "../testing/fake-dashboards";
import { DashboardViewer } from "./dashboard-viewer";

function definition(title: string, sql: string, warehouse: string): Definition {
  return {
    title,
    warehouse_id: warehouse,
    datasets: [{ name: "orders", sql, parameters: [{ name: "since", type: "date", default: "2026-01-01" }] }],
    pages: [{ id: "page_1", title: "Page 1", widgets: [{ id: "w1", type: "kpi", title: "Orders", dataset: "orders", encodings: { y: ["id"], agg: "count" }, position: { x: 0, y: 0, w: 3, h: 3 } }] }],
    filters: [{ id: "region", title: "Region", kind: "field", column: "region", datasets: ["orders"], default: null }],
  };
}

function seed(level: "CAN_VIEW" | "CAN_RUN") {
  const wh = seedWarehouse();
  computeState().acls[wh.id]!.push({ principal: "bob", privileges: ["CAN_USE"] });
  const published = definition("Sales v1", "SELECT id, region FROM published_orders WHERE day >= :since", wh.id);
  const d = seedDashboard(definition("Sales v2", "SELECT id, region FROM draft_orders", wh.id), {
    published: { definition: published, published_at: 1_700_000_000_000, published_by: "ann" },
    acl: { bob: level },
  });
  caller.principal = "bob";
  return d;
}

describe("DashboardViewer", () => {
  beforeEach(() => {
    resetDashboards();
    server.use(...fakeDashboardHandlers);
  });

  it("shows a CAN_VIEW holder only the published version, run as the viewer, with edit and share disabled", async () => {
    const d = seed("CAN_VIEW");
    renderWithProviders(<DashboardViewer id={d.id} />, { url: `/w/default/dashboards/${d.id}`, principal: "bob" });

    expect(await screen.findByRole("heading", { name: "Sales v1" })).toBeInTheDocument();
    expect(screen.queryByRole("radiogroup", { name: "Version" })).not.toBeInTheDocument();
    expect(screen.queryByText("Sales v2")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Edit" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Share" })).toBeDisabled();

    const widget = await screen.findByRole("region", { name: "Orders" });
    expect(await within(widget).findByLabelText("Orders: 2")).toBeInTheDocument();
    const runs = warehouseState().executes.filter((e) => !e.statement.includes("DISTINCT"));
    expect(runs[0]).toMatchObject({ statement: "SELECT id, region FROM published_orders WHERE day >= :since", parameters: [{ name: "since", value: "2026-01-01", type: "DATE" }] });
    expect(runs.some((e) => e.statement.includes("draft_orders"))).toBe(false);
  });

  it("narrows every widget through a field filter with a bound value", async () => {
    const d = seed("CAN_VIEW");
    const { user } = renderWithProviders(<DashboardViewer id={d.id} />, { url: `/w/default/dashboards/${d.id}`, principal: "bob" });
    await screen.findByRole("region", { name: "Orders" });
    await user.click(await screen.findByRole("combobox", { name: "Region" }));
    // The fake gateway answers every statement with its default rows: the first column is 1, 2.
    await user.click(await screen.findByRole("option", { name: "2" }));
    await screen.findByRole("region", { name: "Orders" });
    await vi.waitFor(() => expect(warehouseState().executes.some((e) => e.parameters?.some((p) => p.name === "__f_region" && p.value === "2"))).toBe(true));
    const filtered = warehouseState().executes.find((e) => e.parameters?.some((p) => p.name === "__f_region"))!;
    expect(filtered.statement).toContain('WHERE "region" = :__f_region');
    expect(filtered.statement).not.toMatch(/= '?2'?/);
  });

  it("lets a CAN_RUN holder switch to the draft", async () => {
    const d = seed("CAN_RUN");
    const { user } = renderWithProviders(<DashboardViewer id={d.id} />, { url: `/w/default/dashboards/${d.id}`, principal: "bob" });
    const version = await screen.findByRole("radiogroup", { name: "Version" });
    await user.click(within(version).getByRole("radio", { name: "Draft" }));
    expect(await screen.findByRole("heading", { name: "Sales v2" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Edit" })).toBeDisabled();
  });

  it("says a dashboard is not published yet", async () => {
    const wh = seedWarehouse();
    const d = seedDashboard(definition("Fresh", "SELECT 1", wh.id), { acl: { bob: "CAN_VIEW" } });
    caller.principal = "bob";
    renderWithProviders(<DashboardViewer id={d.id} />, { url: `/w/default/dashboards/${d.id}`, principal: "bob" });
    expect(await screen.findByText("Not published yet")).toBeInTheDocument();
  });
});

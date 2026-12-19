import { screen, within } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import { FAKE_AI_GATEWAY_URL } from "@/test/msw/fake-db";
import { seedWarehouse } from "@/test/msw/fake-warehouse";
import { server } from "@/test/msw/server";
import { renderWithProviders } from "@/test/render";
import type { Definition } from "../api";
import { dashboardStore, fakeDashboardHandlers, resetDashboards, seedDashboard } from "../testing/fake-dashboards";
import { DashboardEditor } from "./dashboard-editor";

function draft(warehouse: string): Definition {
  return { title: "Sales", warehouse_id: warehouse, datasets: [{ name: "orders", sql: "SELECT id, region FROM orders", parameters: [] }], pages: [{ id: "page_1", title: "Page 1", widgets: [] }], filters: [] };
}

function aiDefaults(chat: string | null) {
  server.use(http.get("*/api/1.0/lake/workspaces/:id/ai-functions", () => HttpResponse.json({ chat_endpoint: chat, task_endpoints: {} })));
}

describe("DashboardEditor", () => {
  beforeEach(() => {
    resetDashboards();
    server.use(...fakeDashboardHandlers);
  });

  it("adds a bar widget, picks its fields from the dataset's columns, saves and publishes the draft", async () => {
    const wh = seedWarehouse();
    const d = seedDashboard(draft(wh.id));
    aiDefaults(null);
    const { user } = renderWithProviders(<DashboardEditor id={d.id} />, { url: `/w/default/dashboards/${d.id}/edit` });

    await user.click(await screen.findByRole("button", { name: "Add widget" }));
    await user.click(await screen.findByRole("menuitem", { name: "Bar" }));
    const panel = await screen.findByRole("dialog", { name: /Widget widget_1/ });
    await user.click(within(panel).getByRole("combobox", { name: "X axis" }));
    await user.click(await screen.findByRole("option", { name: /region/ }));
    await user.click(await within(panel).findByRole("checkbox", { name: "id" }));
    await user.click(within(panel).getByRole("combobox", { name: "Aggregation" }));
    await user.click(await screen.findByRole("option", { name: "Sum" }));
    // No default chat endpoint: the suggestion is disabled with the reason.
    expect(within(panel).getByRole("button", { name: "Suggest a chart" })).toBeDisabled();
    await user.click(within(panel).getByRole("button", { name: "Apply" }));

    expect(await screen.findByRole("region", { name: "Bar of orders" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Save" }));
    await vi.waitFor(() => expect(dashboardStore.updates).toHaveLength(1));
    expect(dashboardStore.updates[0]!.pages[0]!.widgets[0]).toMatchObject({
      type: "bar",
      dataset: "orders",
      encodings: { x: "region", y: ["id"], agg: "sum" },
      position: { x: 0, y: 0, w: 6, h: 6 },
    });

    await user.click(screen.getByRole("button", { name: "Publish" }));
    await vi.waitFor(() => expect(dashboardStore.publishes).toEqual([d.id]));
  });

  it("moves a widget with the keyboard on the 12-column grid", async () => {
    const wh = seedWarehouse();
    const def = draft(wh.id);
    def.pages[0]!.widgets.push({ id: "w1", type: "text", title: "Notes", text: "hello", position: { x: 0, y: 0, w: 4, h: 2 } });
    const d = seedDashboard(def);
    aiDefaults(null);
    const { user } = renderWithProviders(<DashboardEditor id={d.id} />, { url: `/w/default/dashboards/${d.id}/edit` });
    const handle = await screen.findByRole("button", { name: /^Move Notes/ });
    handle.focus();
    await user.keyboard("{ArrowRight}{ArrowRight}{Shift>}{ArrowDown}{/Shift}");
    await user.click(screen.getByRole("button", { name: "Save" }));
    await vi.waitFor(() => expect(dashboardStore.updates).toHaveLength(1));
    expect(dashboardStore.updates[0]!.pages[0]!.widgets[0]!.position).toEqual({ x: 2, y: 0, w: 4, h: 3 });
  });

  it("proposes a chart from column names only and applies it when accepted", async () => {
    const wh = seedWarehouse();
    const d = seedDashboard(draft(wh.id));
    aiDefaults("chat-model");
    let sent = "";
    server.use(
      http.post(`${FAKE_AI_GATEWAY_URL}/api/1.0/ai/v1/chat/completions`, async ({ request }) => {
        sent = JSON.stringify(await request.json());
        return HttpResponse.json({ choices: [{ message: { content: '{"type":"bar","title":"Orders by region","x":"region","y":["id"],"agg":"count"}' } }] });
      }),
    );
    const { user } = renderWithProviders(<DashboardEditor id={d.id} />, { url: `/w/default/dashboards/${d.id}/edit` });
    await user.click(await screen.findByRole("tab", { name: /Datasets/ }));
    await user.click(await screen.findByRole("button", { name: "Run" }));
    await user.click(await screen.findByRole("button", { name: "Suggest a chart" }));
    const proposal = await screen.findByRole("region", { name: "Suggested chart" });
    expect(proposal).toHaveTextContent("Bar: Orders by region");
    expect(sent).toContain("region: VARCHAR");
    // Only names and types are sent - no row value of the preview.
    expect(sent).not.toContain("eu");
    await user.click(within(proposal).getByRole("button", { name: "Use this chart" }));
    await user.click(screen.getByRole("tab", { name: /Layout/ }));
    expect(await screen.findByRole("region", { name: "Orders by region" })).toBeInTheDocument();
  });

  it("refuses the editor below CAN_EDIT", async () => {
    const wh = seedWarehouse();
    const d = seedDashboard(draft(wh.id), { owner: "someone", acl: { ann: "CAN_RUN" } });
    renderWithProviders(<DashboardEditor id={d.id} />, { url: `/w/default/dashboards/${d.id}/edit` });
    expect(await screen.findByText("Changing the draft needs CAN_EDIT on this dashboard.")).toBeInTheDocument();
  });
});

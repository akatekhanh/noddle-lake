import { screen, within } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import { TableDetail } from "@/features/catalog/table/table-detail";
import type { QualityMonitor, QualityMonitorRefresh } from "@/lib/api/endpoints/quality";
import { db, seedCatalog, seedSchema, seedTable, TEST_WORKSPACE } from "@/test/msw/fake-db";
import { server } from "@/test/msw/server";
import { renderWithProviders } from "@/test/render";
import { manageReason, refreshReason } from "./quality-tab";

const URL = "/w/default/catalog/sales/raw/orders?tab=quality";
const MONITOR_PATH = "*/api/2.1/unity-catalog/tables/:name/monitor";

function refresh(extra: Partial<QualityMonitorRefresh> = {}): QualityMonitorRefresh {
  return {
    refresh_id: "11111111-1111-4111-8111-111111111111",
    state: "succeeded",
    trigger: "manual",
    jobs: [
      { job_id: "22222222-2222-4222-8222-222222222222", part: "profile" },
      { job_id: "33333333-3333-4333-8333-333333333333", part: "drift" },
    ],
    created_at: Date.now() - 60_000,
    created_by: "ann",
    finished_at: Date.now() - 30_000,
    ...extra,
  };
}

function monitor(extra: Partial<QualityMonitor> = {}): QualityMonitor {
  return {
    table_name: "sales.raw.orders",
    table_id: "44444444-4444-4444-8444-444444444444",
    owner: "ann",
    workspace_id: TEST_WORKSPACE.id,
    definition: { output_schema_name: "raw", time_series: { timestamp_col: "id", granularities: ["1 day"] }, slicing_exprs: ["region"], alerts: [] },
    profile_metrics_table_name: "sales.raw.orders_profile_metrics",
    drift_metrics_table_name: "sales.raw.orders_drift_metrics",
    created_at: 0,
    created_by: "ann",
    latest_refresh: refresh(),
    ...extra,
  };
}

function seed(owner = "ann") {
  seedCatalog("sales", owner);
  seedSchema("sales", "raw", owner);
  seedTable("sales", "raw", "orders", owner);
}

function serve(m: QualityMonitor | null, refreshes: QualityMonitorRefresh[] = []) {
  server.use(
    http.get(MONITOR_PATH, () => (m ? HttpResponse.json(m) : HttpResponse.json({ error_code: "NOT_FOUND", message: "NOT_FOUND: no monitor" }, { status: 404 }))),
    http.get(`${MONITOR_PATH}/refreshes`, () => HttpResponse.json({ refreshes })),
  );
}

describe("Quality tab", () => {
  it("offers to create a monitor and shows the server's refusal inline", async () => {
    seed();
    serve(null);
    server.use(
      http.post(MONITOR_PATH, () =>
        HttpResponse.json({ error_code: "INVALID_PARAMETER_VALUE", message: "INVALID_PARAMETER_VALUE: slicing_exprs[0]: subqueries are not allowed" }, { status: 400 }),
      ),
    );
    const { user } = renderWithProviders(<TableDetail catalog="sales" schema="raw" table="orders" />, { url: URL });
    expect(await screen.findByText("No quality monitor")).toBeInTheDocument();
    const create = await screen.findByRole("button", { name: "Create monitor" });
    await screen.findByLabelText("Your access");
    expect(create).toBeEnabled();
    await user.click(create);
    const panel = await screen.findByRole("dialog", { name: "Create quality monitor" });
    await user.click(within(panel).getByRole("button", { name: "Create" }));
    expect(await within(panel).findByText("Choose the schema the metric tables go to.")).toBeInTheDocument();
    await user.click(within(panel).getByRole("combobox", { name: "Output schema" }));
    await user.click(await screen.findByRole("option", { name: "raw" }));
    await user.click(within(panel).getByRole("button", { name: "Create" }));
    expect(await within(panel).findByText("slicing_exprs[0]: subqueries are not allowed")).toBeInTheDocument();
  });

  it("disables Create monitor without MANAGE, naming the privilege", async () => {
    seed("bob");
    db.current.grants["catalog:sales"] = [{ principal: "ann", privileges: ["BROWSE"] }];
    serve(null);
    renderWithProviders(<TableDetail catalog="sales" schema="raw" table="orders" />, { url: URL });
    expect(await screen.findByText("No quality monitor")).toBeInTheDocument();
    await screen.findByLabelText("Your access");
    const create = await screen.findByRole("button", { name: "Create monitor" });
    expect(create).toBeDisabled();
    expect(screen.getByText(/Needs MANAGE on table sales\.raw\.orders/)).toBeInTheDocument();
  });

  it("shows a monitor, its history, and why it cannot refresh or read metrics", async () => {
    seed();
    const running = refresh({ state: "running", finished_at: null });
    serve(monitor({ latest_refresh: running }), [running, refresh({ refresh_id: "55555555-5555-4555-8555-555555555555", state: "failed", error: "Binder Error: column x not found" })]);
    renderWithProviders(<TableDetail catalog="sales" schema="raw" table="orders" />, { url: URL });
    expect(await screen.findByText("sales.raw.orders_profile_metrics")).toBeInTheDocument();
    expect(screen.getByText("Time series on id (1 day)")).toBeInTheDocument();
    await screen.findByLabelText("Your access");
    expect(screen.getByRole("button", { name: "Refresh now" })).toBeDisabled();
    expect(screen.getByText("A refresh is already running; wait for it to finish.")).toBeInTheDocument();
    const history = await screen.findByRole("table", { name: "Refresh history" });
    expect(within(history).getByText("Binder Error: column x not found")).toBeInTheDocument();
    expect(within(history).getAllByRole("link", { name: "profile" })[0]).toHaveAttribute("href", "/w/default/jobs?run=22222222-2222-4222-8222-222222222222");
    expect(await screen.findByText("No SQL warehouse to read with")).toBeInTheDocument();
  });

  it("explains the refresh and manage reasons", () => {
    const access = { loading: false, known: true, can: { manage: false }, missing: () => "Needs MANAGE on table c.s.t.", ask: "Ask its owner bob or a catalog admin." } as unknown as Parameters<typeof manageReason>[0];
    expect(manageReason(access, false)).toBe("Needs MANAGE on table c.s.t. Ask its owner bob or a catalog admin.");
    expect(manageReason(access, true)).toMatch(/System tables/);
    expect(refreshReason(monitor({ workspace_id: "other" }), "", TEST_WORKSPACE.id)).toMatch(/monitor's workspace/);
    expect(refreshReason(monitor(), "", TEST_WORKSPACE.id)).toBe("");
    expect(refreshReason(monitor(), "Needs MANAGE", TEST_WORKSPACE.id)).toBe("Needs MANAGE");
  });
});

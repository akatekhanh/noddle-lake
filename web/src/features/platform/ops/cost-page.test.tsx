import { screen, within } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import { seedAccount } from "@/test/msw/fake-tenancy";
import { server } from "@/test/msw/server";
import { renderWithProviders } from "@/test/render";
import { PlatformCostPage } from "./cost-page";

const DAY = Date.UTC(2026, 11, 10);

function row(account_id: string, day: number, meter: string, unit: string, quantity: number) {
  return { day, account_id, workspace_id: null, meter, unit, product: null, compute_id: null, quantity, records: 1 };
}

function seedUsage() {
  const acme = seedAccount({ name: "acme", deployment_mode: "saas" });
  const globex = seedAccount({ name: "globex", deployment_mode: "hybrid" });
  let groupBy: string | null = null;
  server.use(
    http.get("*/api/1.0/platform/usage", ({ request }) => {
      groupBy = new URL(request.url).searchParams.get("group_by");
      return HttpResponse.json({
        start_time: 0,
        end_time: 0,
        rows: [
          row(acme.id, DAY, "compute", "NU", 30),
          row(acme.id, DAY + 86_400_000, "sql_warehouse", "NU", 10),
          row(globex.id, DAY, "compute", "NU", 10),
          row(globex.id, DAY, "streaming_ingest", "GB", 500),
        ],
      });
    }),
  );
  return { groupBy: () => groupBy };
}

const render = (url = "/platform/cost") => renderWithProviders(<PlatformCostPage />, { url, workspace: null, principal: "staff" });

describe("PlatformCostPage", () => {
  it("shows NU per account with its mode, without other units or prices", async () => {
    const usage = seedUsage();
    render();
    const table = await screen.findByRole("table", { name: "NU" });
    const acme = await within(table).findByRole("row", { name: /acme/ });
    expect(within(acme).getByText("SaaS")).toBeInTheDocument();
    expect(within(acme).getByText("40 NU")).toBeInTheDocument();
    expect(within(acme).getByText("80.0%")).toBeInTheDocument();
    const globex = within(table).getByRole("row", { name: /globex/ });
    expect(within(globex).getByText("Hybrid")).toBeInTheDocument();
    expect(within(globex).getByText("10 NU")).toBeInTheDocument();
    expect(screen.getByText("50 NU")).toBeInTheDocument();
    expect(usage.groupBy()).toBe("account,day");
    expect(screen.getByText("Pricing comes with ADR-034")).toBeInTheDocument();
  });

  it("sums NU per deployment mode", async () => {
    seedUsage();
    render("/platform/cost?view=mode");
    const table = await screen.findByRole("table", { name: "NU" });
    const saas = await within(table).findByRole("row", { name: /SaaS/ });
    expect(within(saas).getByText("40 NU")).toBeInTheDocument();
    const hybrid = within(table).getByRole("row", { name: /Hybrid/ });
    expect(within(hybrid).getByText("10 NU")).toBeInTheDocument();
  });

  it("sums NU per day across accounts", async () => {
    seedUsage();
    render("/platform/cost?view=day");
    const table = await screen.findByRole("table", { name: "NU" });
    const first = await within(table).findByRole("row", { name: /2026-12-10/ });
    expect(within(first).getByText("40 NU")).toBeInTheDocument();
    expect(within(first).getByText("2")).toBeInTheDocument();
  });
});

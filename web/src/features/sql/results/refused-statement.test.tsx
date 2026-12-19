import { screen, within } from "@testing-library/react";
import { ApiError } from "@/lib/api/errors";
import { seedCatalog, seedSchema, seedTable } from "@/test/msw/fake-db";
import { renderWithProviders } from "@/test/render";
import type { TabRun } from "../run/use-statement-runs";
import { RefusedStatement } from "./refused-statement";

const PATH = "/w/default/sql";
const NO_SELECT = "PERMISSION_DENIED: you do not have SELECT on this table.";

function refused(details?: unknown): ApiError {
  return new ApiError(403, { error_code: "PERMISSION_DENIED", message: NO_SELECT, ...(details ? { details } : {}) });
}

beforeEach(() => {
  seedCatalog("sales", "ann");
  seedSchema("sales", "raw", "ann");
  seedTable("sales", "raw", "orders", "ann");
  seedTable("sales", "raw", "payroll", "bob");
});

describe("RefusedStatement (G1)", () => {
  it("names the table and privilege the server lists in the error's details, not the linter's guess", async () => {
    const sql = "SELECT * FROM sales.raw.orders o JOIN sales.raw.payroll p ON o.id = p.id";
    const error = refused([{ securable_type: "table", full_name: "sales.raw.payroll", privilege: "SELECT" }]);
    const run: TabRun = { kind: "warehouse", sql, phase: "failed", startedAt: 1, error, context: { catalog: "sales", schema: "raw" } };
    renderWithProviders(<RefusedStatement run={run} error={error} />, { url: PATH });
    const alert = screen.getByRole("alert", { name: "Permission denied" });
    expect(await within(alert).findByText(/Ask its owner bob or a catalog admin/)).toBeInTheDocument();
    expect(within(alert).getByRole("link", { name: "Open sales.raw.payroll in Catalog explorer" })).toBeInTheDocument();
    expect(within(alert).queryByText(/sales\.raw\.orders/)).not.toBeInTheDocument();
  });

  it("names the table of a refused metric view even for a statement the linter cannot place", async () => {
    const error = refused([{ securable_type: "table", full_name: "sales.raw.orders", privilege: "SELECT" }]);
    const run: TabRun = { kind: "marts", sql: "SELECT 1", phase: "failed", startedAt: 1, error };
    renderWithProviders(<RefusedStatement run={run} error={error} />, { url: PATH });
    const alert = screen.getByRole("alert", { name: "Permission denied" });
    expect(await within(alert).findByRole("link", { name: "Open sales.raw.orders in Catalog explorer" })).toBeInTheDocument();
    expect(within(alert).getAllByText(/SELECT/).length).toBeGreaterThan(0);
  });

  it("keeps the copy when the server names nothing and there is nothing to look up", () => {
    const error = refused();
    const run: TabRun = { kind: "marts", sql: "select * from orders", phase: "failed", startedAt: 1, error };
    renderWithProviders(<RefusedStatement run={run} error={error} />, { url: PATH });
    expect(screen.getByRole("alert", { name: "Permission denied" })).toHaveTextContent("you do not have SELECT on this table.");
  });
});

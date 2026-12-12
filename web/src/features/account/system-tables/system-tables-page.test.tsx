import { screen, within } from "@testing-library/react";
import { db } from "@/test/msw/fake-db";
import { caller } from "@/test/msw/fake-metastore";
import { renderWithProviders } from "@/test/render";
import { SystemTablesPage } from "./system-tables-page";

describe("SystemTablesPage", () => {
  beforeEach(() => {
    caller.principal = "root";
  });

  it("lists each system table with its columns, key, pending rows and export state", async () => {
    db.current.systemTables = {
      catalog: "system",
      tables: [
        {
          full_name: "system.access.audit",
          key_columns: ["event_id"],
          columns: [
            { name: "event_id", type: "string" },
            { name: "event_time", type: "timestamp" },
            { name: "status_code", type: "int" },
          ],
          pending_rows: 1234,
          last_exported_at: Date.now() - 120_000,
          last_job: { id: crypto.randomUUID(), status: "succeeded" },
        },
        {
          full_name: "system.lakeflow.job_runs",
          key_columns: ["job_id"],
          columns: [{ name: "job_id", type: "string" }],
          pending_rows: 0,
          last_exported_at: null,
          last_job: null,
        },
      ],
    };
    renderWithProviders(<SystemTablesPage />, { url: "/account/system-tables", workspace: null, principal: "root" });
    const audit = await screen.findByRole("row", { name: /system\.access\.audit/ });
    const columns = within(audit).getByRole("list", { name: "Columns of system.access.audit" });
    expect(within(columns).getAllByRole("listitem")).toHaveLength(3);
    expect(within(within(columns).getAllByRole("listitem")[0]!).getByRole("img", { name: "key" })).toBeInTheDocument();
    expect(within(within(columns).getAllByRole("listitem")[1]!).queryByRole("img", { name: "key" })).not.toBeInTheDocument();
    expect(within(audit).getByText("1,234")).toBeInTheDocument();
    expect(within(audit).getByText("2 min ago")).toBeInTheDocument();
    expect(within(audit).getByText("Succeeded")).toBeInTheDocument();
    const jobs = screen.getByRole("row", { name: /system\.lakeflow\.job_runs/ });
    expect(within(jobs).getByText("never")).toBeInTheDocument();
    expect(within(jobs).getByText("No export yet")).toBeInTheDocument();
  });

  it("explains how to grant and query, and links to the catalog explorer", async () => {
    renderWithProviders(<SystemTablesPage />, { url: "/account/system-tables", workspace: null, principal: "root" });
    expect(await screen.findByText("No system tables")).toBeInTheDocument();
    expect(screen.getByText("How to read a system table")).toBeInTheDocument();
    expect(screen.getByLabelText("SQL job example").textContent).toContain("FROM lake.access.audit");
    expect(screen.getByLabelText("DuckDB example").textContent).toContain("ATTACH 'system' AS sys");
    const link = await screen.findByRole("link", { name: "Open the system catalog in default" });
    expect(link).toHaveAttribute("href", "/w/default/catalog/system");
  });
});

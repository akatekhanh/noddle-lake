import { screen, within } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import { ai } from "@/test/msw/fake-ai";
import { seedCatalog, seedSchema } from "@/test/msw/fake-db";
import { server } from "@/test/msw/server";
import { renderWithProviders } from "@/test/render";
import { FeatureTablesPage } from "./feature-tables-page";

type User = ReturnType<typeof renderWithProviders>["user"];

async function pick(user: User, label: string, option: string) {
  await user.click(screen.getByRole("combobox", { name: label }));
  await user.click(await screen.findByRole("option", { name: option }));
}

describe("FeatureTablesPage", () => {
  // Phase 17 (P17c): the page also lists online tables (none here).
  beforeEach(() => server.use(http.get("*/api/1.0/lake/online-tables", () => HttpResponse.json({ online_tables: [] }))));

  it("lists feature tables with keys and a link to the catalog table page", async () => {
    ai.current.featureTables.push({ full_name: "main.fs.customers", primary_keys: ["customer_id"], timestamp_key: "ts", owner: "ann", comment: "Spend per customer" });
    renderWithProviders(<FeatureTablesPage />, { url: "/w/default/features" });
    const table = await screen.findByRole("table", { name: "Feature tables" });
    const row = await within(table).findByRole("row", { name: /main\.fs\.customers/ });
    expect(within(row).getByRole("link", { name: "main.fs.customers" })).toHaveAttribute("href", "/w/default/catalog/main/fs/customers");
    expect(within(row).getByText("customer_id")).toBeInTheDocument();
    expect(within(row).getByText("time series")).toBeInTheDocument();
  });

  it("creates a feature table with primary keys and a timestamp key", async () => {
    seedCatalog("main");
    seedSchema("main", "fs");
    const { user } = renderWithProviders(<FeatureTablesPage />, { url: "/w/default/features" });
    await screen.findByRole("table", { name: "Feature tables" });
    await user.click(screen.getAllByRole("button", { name: "Create feature table" })[0]!);
    const panel = await screen.findByRole("dialog", { name: "Create feature table" });
    await pick(user, "Location catalog", "main");
    await pick(user, "Location schema", "fs");
    await user.type(within(panel).getByLabelText("Table name"), "customer_features");
    await user.type(within(panel).getByLabelText("Column 2 name"), "ts");
    await pick(user, "Column 2 type", "timestamp");
    await user.click(within(panel).getByRole("button", { name: "Add column" }));
    await user.type(within(panel).getByLabelText("Column 3 name"), "spend");
    await pick(user, "Column 3 type", "double");

    await user.click(within(panel).getByRole("checkbox", { name: "id" }));
    await user.click(within(panel).getByRole("button", { name: "Create" }));
    expect(await within(panel).findByText("Pick at least one primary key column.")).toBeInTheDocument();
    await user.click(within(panel).getByRole("checkbox", { name: "id" }));
    await pick(user, "Timestamp key", "ts");
    await user.click(within(panel).getByRole("button", { name: "Create" }));

    expect(await screen.findByText("Feature table main.fs.customer_features created.")).toBeInTheDocument();
    expect(ai.current.calls.find((c) => c.op === "createFeatureTable")?.body).toEqual({
      full_name: "main.fs.customer_features",
      primary_keys: ["id"],
      timestamp_key: "ts",
      columns: [
        { name: "id", type: "long" },
        { name: "ts", type: "timestamp" },
        { name: "spend", type: "double" },
      ],
    });
    expect(await screen.findByRole("link", { name: "main.fs.customer_features" })).toBeInTheDocument();
  });
});

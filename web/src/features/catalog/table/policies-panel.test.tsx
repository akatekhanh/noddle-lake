import { screen, within } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import { db, seedTable } from "@/test/msw/fake-db";
import { server } from "@/test/msw/server";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { PoliciesPanel } from "./policies-panel";

const NAME = "sales.raw.orders";

describe("PoliciesPanel", () => {
  it("sets a row filter in a slide-over, showing server validation inline", async () => {
    const table = seedTable("sales", "raw", "orders");
    const { user } = renderWithProviders(<PoliciesPanel table={NAME} columns={table.columns} />);
    await user.click(await screen.findByRole("button", { name: "Add row filter" }));
    expect(currentUrl().searchParams.get("drawer")).toBe("row-filter");
    const panel = screen.getByRole("dialog", { name: "Add row filter" });
    expect(within(panel).getByText("Expression language")).toBeInTheDocument();
    const field = within(panel).getByLabelText("Filter expression");
    await user.type(field, "region IN (select 1)");
    await user.click(within(panel).getByRole("button", { name: "Save" }));
    expect(await within(panel).findByText("subqueries are not allowed in a policy")).toBeInTheDocument();
    expect(field).toHaveAttribute("aria-invalid", "true");
    await user.clear(field);
    await user.type(field, "region = 'eu'");
    await user.click(within(panel).getByRole("button", { name: "Save" }));
    expect(await screen.findByText("Row filter saved.")).toBeInTheDocument();
    expect(screen.getByTestId("row-filter-expression")).toHaveTextContent("region = 'eu'");
    expect(currentUrl().searchParams.get("drawer")).toBeNull();
  });

  it("removes a row filter after confirmation", async () => {
    seedTable("sales", "raw", "orders");
    db.current.policies[NAME] = { table_id: "t", full_name: NAME, row_filter: { expression: "true", updated_by: "ann", updated_at: 1 }, column_masks: [] };
    const { user } = renderWithProviders(<PoliciesPanel table={NAME} columns={undefined} />);
    await user.click(await screen.findByRole("button", { name: "Remove" }));
    await user.click(screen.getByRole("button", { name: "Remove filter" }));
    expect(await screen.findByText("No row filter")).toBeInTheDocument();
  });

  it("adds a mask only on unmasked columns", async () => {
    const table = seedTable("sales", "raw", "orders");
    db.current.policies[NAME] = { table_id: "t", full_name: NAME, row_filter: null, column_masks: [{ column: "email", expression: "'***'", updated_by: "ann", updated_at: 1 }] };
    const { user } = renderWithProviders(<PoliciesPanel table={NAME} columns={table.columns} />);
    await user.click(await screen.findByRole("button", { name: "Add mask" }));
    const panel = screen.getByRole("dialog", { name: "Add column mask" });
    await user.click(within(panel).getByRole("combobox"));
    expect(screen.queryByRole("option", { name: /email/ })).not.toBeInTheDocument();
    await user.click(screen.getByRole("option", { name: /region/ }));
    await user.type(within(panel).getByLabelText("Mask expression"), "'xx'");
    await user.click(within(panel).getByRole("button", { name: "Save" }));
    expect(await screen.findByText("Mask on region saved.")).toBeInTheDocument();
    expect(db.current.policies[NAME]!.column_masks.map((m) => m.column).sort()).toEqual(["email", "region"]);
  });

  it("explains that policies need MANAGE", async () => {
    server.use(
      http.get("*/api/1.0/lake/tables/:name/policies", () =>
        HttpResponse.json({ error_code: "PERMISSION_DENIED", message: "PERMISSION_DENIED: MANAGE required" }, { status: 403 }),
      ),
    );
    renderWithProviders(<PoliciesPanel table={NAME} columns={undefined} owner="ann" />);
    expect(await screen.findByText(`You don't have MANAGE on ${NAME}`)).toBeInTheDocument();
    expect(screen.getByText("Ask its owner ann or a catalog admin.")).toBeInTheDocument();
    expect(screen.queryByText(/MANAGE required/)).not.toBeInTheDocument();
  });

  it("calls from the route's workspace", async () => {
    renderWithProviders(<PoliciesPanel table={NAME} columns={undefined} />, { url: "/w/default/catalog/sales/raw/orders" });
    await screen.findByText("No row filter");
    expect(db.current.requests.find((r) => r.path.endsWith("/policies"))?.workspace).toBe("default");
  });
});

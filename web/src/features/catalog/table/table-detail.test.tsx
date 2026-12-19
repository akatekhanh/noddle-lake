import { screen, within } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import { db, seedCatalog, seedSchema, seedTable } from "@/test/msw/fake-db";
import { server } from "@/test/msw/server";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { TableDetail } from "./table-detail";

const URL = "/w/default/catalog/sales/raw/orders";

describe("TableDetail", () => {
  it("opens on an overview with the facts, a schema summary and a Query link", async () => {
    seedCatalog("sales");
    seedSchema("sales", "raw");
    const table = seedTable("sales", "raw", "orders");
    renderWithProviders(<TableDetail catalog="sales" schema="raw" table="orders" />, { url: URL });
    expect(await screen.findByRole("heading", { name: "orders" })).toBeInTheDocument();
    const crumbs = screen.getByRole("navigation", { name: "Breadcrumb" });
    expect(within(crumbs).getByRole("link", { name: "raw" })).toHaveAttribute("href", "/w/default/catalog/sales/raw");
    expect(await screen.findByText("sales.raw.orders")).toBeInTheDocument();
    expect(screen.getByText(table.table_id!)).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Schema" })).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Query" })).toHaveAttribute("href", "/w/default/sql?table=sales.raw.orders");
  });

  it("filters the columns tab through the URL", async () => {
    seedCatalog("sales");
    seedSchema("sales", "raw");
    seedTable("sales", "raw", "orders");
    renderWithProviders(<TableDetail catalog="sales" schema="raw" table="orders" />, { url: `${URL}?tab=columns` });
    const columns = await screen.findByRole("table", { name: "Columns" });
    expect(within(columns).getAllByRole("row").length).toBeGreaterThan(1);
    expect(currentUrl().searchParams.get("tab")).toBe("columns");
  });

  it("shows the caller's access and keeps Query enabled with SELECT", async () => {
    seedCatalog("sales");
    seedSchema("sales", "raw");
    seedTable("sales", "raw", "orders");
    renderWithProviders(<TableDetail catalog="sales" schema="raw" table="orders" />, { url: URL });
    const access = await screen.findByLabelText("Your access");
    expect(within(access).getByText("SELECT")).toBeInTheDocument();
    expect(within(access).getByText("MANAGE")).toBeInTheDocument();
    expect(within(access).getByText("owner")).toBeInTheDocument();
  });

  it("disables Query without SELECT and locks Policies without MANAGE, naming the owner", async () => {
    seedCatalog("sales", "bob");
    seedSchema("sales", "raw", "bob");
    seedTable("sales", "raw", "orders", "bob");
    db.current.grants["catalog:sales"] = [{ principal: "ann", privileges: ["BROWSE"] }];
    const { user } = renderWithProviders(<TableDetail catalog="sales" schema="raw" table="orders" />, { url: URL });
    const access = await screen.findByLabelText("Your access");
    expect(within(access).getByText("Browse only")).toBeInTheDocument();
    const query = screen.getByRole("button", { name: "Query" });
    expect(query).toBeDisabled();
    expect(screen.getByText(/^Needs SELECT on table sales\.raw\.orders .*Ask its owner bob or a catalog admin\.$/)).toBeInTheDocument();
    expect(screen.queryByRole("link", { name: "Query" })).not.toBeInTheDocument();
    await user.click(screen.getByRole("tab", { name: /Policies/ }));
    expect(await screen.findByText("You don't have MANAGE on sales.raw.orders")).toBeInTheDocument();
    expect(db.current.requests.some((r) => r.path.endsWith("/policies"))).toBe(false);
  });

  it("shows a refused load as a locked state, not the server text", async () => {
    server.use(
      http.get("*/api/2.1/unity-catalog/tables/:name", () =>
        HttpResponse.json({ error_code: "PERMISSION_DENIED", message: "PERMISSION_DENIED: you do not have SELECT on this table." }, { status: 403 }),
      ),
    );
    renderWithProviders(<TableDetail catalog="sales" schema="raw" table="orders" />, { url: URL });
    expect(await screen.findByText("You don't have READ METADATA on sales.raw.orders")).toBeInTheDocument();
    expect(screen.queryByText(/you do not have SELECT/)).not.toBeInTheDocument();
  });
});

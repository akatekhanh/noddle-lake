import { screen, waitFor } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import { seedWarehouse, warehouseState } from "@/test/msw/fake-warehouse";
import { server } from "@/test/msw/server";
import { renderWithProviders } from "@/test/render";
import { typeSql } from "../editor/codemirror/testing";
import { SqlWorkbench } from "../sql-workbench";

/** 120 catalogs served 50 at a time (listCatalogs has no name filter). */
function pagedCatalogs() {
  const all = Array.from({ length: 120 }, (_, i) => ({
    id: `id-${i}`,
    name: `cat_${String(i).padStart(3, "0")}`,
    owner: "ann",
    created_at: 1,
    created_by: "ann",
    isolation_mode: "OPEN",
    properties: {},
  }));
  const requests: URLSearchParams[] = [];
  server.use(
    http.get("*/api/2.1/unity-catalog/catalogs", ({ request }) => {
      const query = new URL(request.url).searchParams;
      requests.push(query);
      const start = Number(query.get("page_token") ?? 0);
      const max = Number(query.get("max_results") ?? 1000);
      const next = start + max < all.length ? String(start + max) : undefined;
      return HttpResponse.json({ catalogs: all.slice(start, start + max), ...(next ? { next_page_token: next } : {}) });
    }),
  );
  return requests;
}

describe("SQL target bar", () => {
  it("finds a catalog past the first page by searching, and runs with it as the default", async () => {
    seedWarehouse();
    const requests = pagedCatalogs();
    const { user } = renderWithProviders(<SqlWorkbench />, { url: "/w/default/sql" });
    await screen.findByText(/Statements run on analytics as you/);
    const picker = screen.getByRole("combobox", { name: "Catalog" });
    await user.click(picker);
    expect(await screen.findByRole("option", { name: "cat_049" })).toBeInTheDocument();
    expect(screen.queryByRole("option", { name: "cat_110" })).not.toBeInTheDocument();
    expect(screen.getByRole("option", { name: "Load more catalogs" })).toBeInTheDocument();

    // Not among the loaded 50: the search loads the next pages until it matches.
    await user.type(picker, "110");
    await user.click(await screen.findByRole("option", { name: "cat_110" }));
    expect(picker).toHaveValue("cat_110");
    expect(requests.map((q) => q.get("page_token"))).toEqual([null, "50", "100"]);
    await waitFor(() => expect(screen.getByRole("combobox", { name: "Schema" })).toBeEnabled());

    await typeSql("SELECT 1");
    await user.click(screen.getByRole("button", { name: "Run" }));
    await waitFor(() => expect(warehouseState().executes[0]).toMatchObject({ catalog: "cat_110" }));
    // Renders the whole workbench and loads three catalog pages: slower than one default timeout under a full parallel run.
  }, 15_000);
});

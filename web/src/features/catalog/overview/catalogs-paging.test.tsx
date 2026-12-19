import { screen } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import { server } from "@/test/msw/server";
import { renderWithProviders } from "@/test/render";
import { CatalogsOverview } from "./catalogs-overview";

/** 120 catalogs served 50 at a time, with max_results honoured. */
function pagedCatalogs() {
  const all = Array.from({ length: 120 }, (_, i) => ({
    id: `id-${i}`,
    name: `cat_${String(i).padStart(3, "0")}`,
    owner: "ann",
    created_at: 1,
    created_by: "ann",
    isolation_mode: i % 10 === 0 ? "ISOLATED" : "OPEN",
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

describe("CatalogsOverview paging", () => {
  it("loads 50 catalogs at a time and counts what is loaded", async () => {
    const requests = pagedCatalogs();
    const { user } = renderWithProviders(<CatalogsOverview />, { url: "/w/default/catalog" });
    expect(await screen.findByText("cat_000")).toBeInTheDocument();
    expect(requests).toHaveLength(1);
    expect(requests[0]!.get("max_results")).toBe("50");
    expect(screen.getByRole("button", { name: /^Catalogs\s*50\+/ })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /^Isolated\s*5\+/ })).toBeInTheDocument();
    expect(screen.getByText("50 catalogs loaded, more on the server")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Load more" }));
    expect(await screen.findByText("100 catalogs loaded, more on the server")).toBeInTheDocument();
    expect(requests[1]!.get("page_token")).toBe("50");
    await user.click(screen.getByRole("button", { name: "Load more" }));
    expect(await screen.findByRole("button", { name: /^Catalogs\s*120\b/ })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Load more" })).not.toBeInTheDocument();
    expect(requests).toHaveLength(3);
  });

  it("says a filter only searched the loaded catalogs", async () => {
    pagedCatalogs();
    const { user } = renderWithProviders(<CatalogsOverview />, { url: "/w/default/catalog" });
    await screen.findByText("cat_000");
    await user.type(screen.getByRole("searchbox", { name: "Filter catalogs" }), "cat_110");
    expect(await screen.findByText(/No loaded catalog name or comment contains "cat_110". Load more to search further./)).toBeInTheDocument();
  });
});

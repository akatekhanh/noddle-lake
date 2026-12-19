import { screen, waitFor, within } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import { server } from "@/test/msw/server";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import type { SearchResult, SearchResults } from "./api";
import { objectSearchSource } from "./command-source";
import { matchNote, resultHref, resultIconKind } from "./results";
import { parseTypes, SearchPage } from "./search-page";

const ROOT = "/w/default";

function result(type: SearchResult["type"], full: string, extra: Partial<SearchResult> = {}): SearchResult {
  const parts = full.split(".");
  return {
    type,
    name: parts[parts.length - 1]!,
    full_name: full,
    catalog_name: parts.length > 1 ? parts[0] : undefined,
    schema_name: parts.length > 2 ? parts[1] : undefined,
    match: "prefix",
    matched_columns: [],
    browse_only: false,
    ...extra,
  };
}

/** searchObjects behind MSW, answering `answer` and recording the query strings. */
function fakeSearch(answer: SearchResults) {
  const asked: URLSearchParams[] = [];
  server.use(
    http.get("*/api/1.0/lake/search", ({ request }) => {
      asked.push(new URL(request.url).searchParams);
      return HttpResponse.json(answer);
    }),
  );
  return asked;
}

describe("search results", () => {
  it("links every type to its console page", () => {
    expect(resultHref(ROOT, result("catalog", "main"))).toBe("/w/default/catalog/main");
    expect(resultHref(ROOT, { ...result("schema", "main.sales"), name: "sales", schema_name: "sales" })).toBe("/w/default/catalog/main/sales");
    expect(resultHref(ROOT, result("table", "main.sales.orders"))).toBe("/w/default/catalog/main/sales/orders");
    expect(resultHref(ROOT, result("view", "main.sales.daily"))).toBe("/w/default/catalog/main/sales/daily");
    expect(resultHref(ROOT, result("volume", "main.sales.files"))).toBe("/w/default/catalog/main/sales/files?type=volume");
    expect(resultHref(ROOT, result("registered_model", "main.ml.churn"))).toBe("/w/default/catalog/main/ml/churn?type=model");
    expect(resultHref(ROOT, result("serving_endpoint", "chat"))).toBe("/w/default/serving/chat");
    expect(resultHref(ROOT, result("vector_index", "main.docs.idx"))).toBe("/w/default/vector-search/indexes/main.docs.idx");
    expect(resultIconKind(result("view", "a.b.c", { table_type: "MATERIALIZED_VIEW" }))).toBe("materialized_view");
    expect(resultIconKind(result("serving_endpoint", "chat"))).toBeNull();
    expect(matchNote(result("table", "a.b.c", { match: "column", matched_columns: ["customer_id"] }))).toBe("Column customer_id");
    expect(parseTypes("view,nope,table")).toEqual(["table", "view"]);
  });

  it("feeds the command palette's Objects section and ends with See all results", async () => {
    const asked = fakeSearch({ results: [result("table", "main.sales.orders")], facets: [], truncated: false });
    const items = await objectSearchSource(ROOT).search("orders", new AbortController().signal);
    expect(asked[0]!.get("q")).toBe("orders");
    expect(asked[0]!.get("max_results")).toBe("8");
    expect(items.map((i) => [i.label, i.href])).toEqual([
      ["main.sales.orders", "/w/default/catalog/main/sales/orders"],
      ['See all results for "orders"', "/w/default/search?q=orders"],
    ]);
    expect(items[0]!.hint).toBe("Table");
  });
});

describe("SearchPage", () => {
  it("shows ranked results with type facets and filters by type through the URL", async () => {
    const asked = fakeSearch({
      results: [
        result("table", "main.sales.orders", { match: "exact", owner: "ann", comment: "One row per order" }),
        result("table", "main.sales.lines", { match: "column", matched_columns: ["order_id"] }),
        result("view", "main.sales.orders_daily", { match: "token", browse_only: true }),
      ],
      facets: [
        { type: "table", count: 2 },
        { type: "view", count: 1 },
        { type: "catalog", count: 0 },
      ],
      truncated: true,
    });
    const { user } = renderWithProviders(<SearchPage />, { url: "/w/default/search?q=orders" });
    const table = await screen.findByRole("table", { name: "Search results" });
    await within(table).findByRole("link", { name: "main.sales.orders" });
    const rows = within(table).getAllByRole("row");
    expect(rows[1]).toHaveTextContent("main.sales.orders");
    expect(rows[1]).toHaveTextContent("One row per order");
    expect(rows[2]).toHaveTextContent("Column order_id");
    expect(within(rows[3]!).getByRole("img", { name: /browse/i })).toBeInTheDocument();
    expect(within(table).getByRole("link", { name: "main.sales.orders" })).toHaveAttribute("href", "/w/default/catalog/main/sales/orders");
    expect(screen.getByRole("note")).toHaveTextContent(/add words/);
    const facets = screen.getByRole("group", { name: "Object types" });
    expect(within(facets).queryByRole("button", { name: /Catalogs/ })).not.toBeInTheDocument();
    await user.click(within(facets).getByRole("button", { name: /Views/ }));
    expect(currentUrl().searchParams.get("type")).toBe("view");
    await waitFor(() => expect(asked.some((q) => q.get("types") === "view")).toBe(true));
  });

  it("asks for a query before searching", async () => {
    const asked = fakeSearch({ results: [], facets: [], truncated: false });
    renderWithProviders(<SearchPage />, { url: "/w/default/search" });
    expect(await screen.findByText("Search the catalog")).toBeInTheDocument();
    expect(asked).toHaveLength(0);
  });
});

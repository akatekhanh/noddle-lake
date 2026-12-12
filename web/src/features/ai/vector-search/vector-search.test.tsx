import { screen, within } from "@testing-library/react";
import { ai, seedServingEndpoint, seedVectorEndpoint, seedVectorIndex } from "@/test/msw/fake-ai";
import { seedCatalog, seedSchema, seedTable } from "@/test/msw/fake-db";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { IndexDetail } from "./index-detail";
import { VectorSearchPage } from "./vector-search-page";

type User = ReturnType<typeof renderWithProviders>["user"];

async function pick(user: User, label: string, option: string | RegExp) {
  await user.click(screen.getByRole("combobox", { name: label }));
  await user.click(await screen.findByRole("option", { name: option }));
}

describe("VectorSearchPage", () => {
  it("creates an endpoint and lists endpoints with state and index count", async () => {
    seedVectorEndpoint("vs-main", { index_count: 3 });
    const { user } = renderWithProviders(<VectorSearchPage />, { url: "/w/default/vector-search" });
    const table = await screen.findByRole("table", { name: "Vector search endpoints" });
    const row = await within(table).findByRole("row", { name: /vs-main/ });
    expect(within(row).getByText("Online")).toBeInTheDocument();
    expect(within(row).getByText("3")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Create endpoint" }));
    const dialog = screen.getByRole("dialog", { name: "Create vector search endpoint" });
    await user.type(within(dialog).getByLabelText("Name"), "vs-docs");
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await screen.findByText("Endpoint vs-docs is provisioning.")).toBeInTheDocument();
    expect(await within(table).findByRole("row", { name: /vs-docs/ })).toHaveTextContent("Provisioning");
  });

  it("lists the indexes of an endpoint and opens one", async () => {
    seedVectorEndpoint("vs-main", { index_count: 2 });
    seedVectorEndpoint("vs-other");
    seedVectorIndex("main.docs.articles_idx");
    seedVectorIndex("main.docs.faq_idx", { status: "SYNCING", indexed_rows: 40 });
    seedVectorIndex("main.docs.elsewhere_idx", { endpoint_name: "vs-other" });
    const { user } = renderWithProviders(<VectorSearchPage />, { url: "/w/default/vector-search?endpoint=vs-main" });
    const panel = await screen.findByRole("dialog", { name: "vs-main" });
    const table = await within(panel).findByRole("table", { name: "Indexes on vs-main" });
    expect(await within(table).findByRole("row", { name: /main\.docs\.articles_idx/ })).toHaveTextContent("1,200");
    expect(within(table).getByRole("row", { name: /main\.docs\.faq_idx/ })).toHaveTextContent("Syncing");
    expect(within(table).queryByText("main.docs.elsewhere_idx")).not.toBeInTheDocument();
    await user.click(within(table).getByRole("button", { name: "main.docs.articles_idx" }));
    expect(currentUrl().pathname).toBe("/w/default/vector-search/indexes/main.docs.articles_idx");
  });

  it("creates a delta-sync index from a text column embedded by a serving endpoint", async () => {
    seedVectorEndpoint("vs-main");
    seedCatalog("main");
    seedSchema("main", "docs");
    seedTable("main", "docs", "articles");
    seedServingEndpoint("embedder", {}, { served_entities: [{ name: "e", entity_name: "openai", external_model: { connection: "openai", provider_model: "text-embedding-3-small", task: "embeddings" } }] });
    seedServingEndpoint("chat-only", {}, { served_entities: [{ name: "c", entity_name: "openai", external_model: { connection: "openai", provider_model: "gpt-4o-mini", task: "chat" } }] });
    const { user } = renderWithProviders(<VectorSearchPage />, { url: "/w/default/vector-search?endpoint=vs-main" });
    const panel = await screen.findByRole("dialog", { name: "vs-main" });
    await user.click(within(panel).getByRole("button", { name: "Create index" }));
    const editor = await screen.findByRole("dialog", { name: "Create vector index" });
    expect(within(editor).getByRole("combobox", { name: "Vector search endpoint" })).toHaveTextContent("vs-main");

    await pick(user, "Index location catalog", "main");
    await pick(user, "Index location schema", "docs");
    await user.type(within(editor).getByLabelText("Index name"), "articles_idx");
    await pick(user, "Source table catalog", "main");
    await pick(user, "Source table schema", "docs");
    await pick(user, "Source table table", "articles");
    await pick(user, "Primary key", /^id/);
    await pick(user, "Text column", /^region/);
    await user.click(screen.getByRole("combobox", { name: "Embedding endpoint" }));
    expect(await screen.findByRole("option", { name: "embedder" })).toBeInTheDocument();
    expect(screen.queryByRole("option", { name: "chat-only" })).not.toBeInTheDocument();
    await user.click(screen.getByRole("option", { name: "embedder" }));
    await pick(user, "Sync mode", "Continuous");
    await user.click(within(editor).getByRole("button", { name: "Create" }));

    expect(await screen.findByText("Index main.docs.articles_idx created; its first sync is queued.")).toBeInTheDocument();
    expect(ai.current.calls.find((c) => c.op === "createVectorIndex")?.body).toEqual({
      name: "main.docs.articles_idx",
      endpoint_name: "vs-main",
      source_table: "main.docs.articles",
      primary_key: "id",
      embedding_source_column: "region",
      embedding_endpoint: "embedder",
      sync: "continuous",
    });
    expect(currentUrl().pathname).toBe("/w/default/vector-search/indexes/main.docs.articles_idx");
  });
});

describe("IndexDetail", () => {
  it("shows status, rows and the last synced snapshot, and queues a sync", async () => {
    seedVectorIndex("main.docs.articles_idx");
    const { user } = renderWithProviders(<IndexDetail name="main.docs.articles_idx" />, { url: "/w/default/vector-search/indexes/main.docs.articles_idx" });
    expect(await screen.findByText("Last synced snapshot")).toBeInTheDocument();
    expect(screen.getAllByText(/1,200/).length).toBeGreaterThan(0);
    expect(screen.getByText("Last synced snapshot").nextSibling).toHaveTextContent("7");
    await user.click(screen.getByRole("button", { name: "Sync now" }));
    expect(await screen.findByText("Sync of main.docs.articles_idx queued.")).toBeInTheDocument();
    expect(ai.current.calls.some((c) => c.op === "syncVectorIndex")).toBe(true);
    expect((await screen.findAllByText("Syncing")).length).toBeGreaterThan(0);
  });

  it("queries the index through the AI gateway and shows rows with scores, only the columns asked for", async () => {
    seedCatalog("main");
    seedSchema("main", "docs");
    seedTable("main", "docs", "articles");
    seedVectorIndex("main.docs.articles_idx");
    ai.current.vectorRows["main.docs.articles_idx"] = {
      columns: ["id", "region", "email", "score"],
      rows: [
        [7, "EU", "a@example.test", 0.91234],
        [3, "US", "b@example.test", 0.8],
      ],
    };
    const { user } = renderWithProviders(<IndexDetail name="main.docs.articles_idx" />, { url: "/w/default/vector-search/indexes/main.docs.articles_idx" });
    await user.type(await screen.findByLabelText("Query text"), "refunds in europe");
    await user.click(await screen.findByRole("checkbox", { name: "id" }));
    await user.click(screen.getByRole("checkbox", { name: "region" }));
    const n = screen.getByLabelText("Results");
    await user.clear(n);
    await user.type(n, "1");
    await user.click(screen.getByRole("button", { name: "Search" }));

    const results = await screen.findByRole("table", { name: "Query results" });
    expect(within(results).getByRole("columnheader", { name: /score/ })).toBeInTheDocument();
    expect(within(results).queryByRole("columnheader", { name: /email/ })).not.toBeInTheDocument();
    expect(within(results).getByText("0.9123")).toBeInTheDocument();
    expect(within(results).queryByText("US")).not.toBeInTheDocument();
    const call = ai.current.calls.find((c) => c.op === "queryVectorIndex");
    expect(call).toMatchObject({ body: { query_text: "refunds in europe", num_results: 1, columns: ["id", "region"] } });
    expect(call?.token).toMatch(/^token-/);
  });
});

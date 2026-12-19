import { expect as baseExpect, test, type APIRequestContext } from "@playwright/test";
import { qaAdmin, createTable } from "./helpers";
import { signIn } from "./admin-setup";
import { qa, qaShot } from "./qa";
import { ai, card, endpointReady, externalEndpoint, freshWorkspace, pick, providerConnection, stamp, startFakeProvider, UNREACHABLE_BASE_URL } from "./qa-ai";

// Vector search over the real dev stack (phase 10): the endpoints list and
// its empty state, create endpoint (dialog, name rule), the endpoint
// slide-over with its indexes, create index from a catalog table with an
// embedding serving endpoint, the index page and its similarity query
// through the AI gateway (a fake embeddings provider on loopback), and the
// error states of a query and of an index that does not exist.

// next dev compiles a route on its first visit; give first paints room.
const expect = baseExpect.configure({ timeout: 15_000 });

/** A catalog `vs_<s>` with schema raw and an empty Iceberg table docs(id, region) in `ws`. */
async function sourceTable(request: APIRequestContext, ws: string, s: string): Promise<string> {
  const catalog = `vs_${s}`;
  await ai(request, ws, "POST", "/2.1/unity-catalog/catalogs", { name: catalog });
  await ai(request, ws, "POST", "/2.1/unity-catalog/schemas", { name: "raw", catalog_name: catalog });
  await createTable(request, qaAdmin(), catalog, "raw", "docs");
  return catalog;
}

test("an empty workspace shows the vector search empty state", async ({ page, request }, testInfo) => {
  qa(testInfo, "ai-vector-search-empty", "Vector search lists no endpoints with an empty state that offers Create endpoint");
  const ws = await freshWorkspace(request, `vse_${stamp(testInfo)}`);
  await signIn(page, qaAdmin());
  await page.goto(`/w/${ws}/vector-search`);
  await expect(page.getByRole("heading", { name: "Vector search", level: 1 })).toBeVisible();
  const table = page.getByRole("table", { name: "Vector search endpoints" });
  const empty = page.getByText("No vector search endpoints");
  await expect(empty).toBeVisible();
  await expect(page.getByRole("button", { name: "Create endpoint" })).toHaveCount(2);
  await qaShot(page, testInfo, "ai-vector-search-empty", table.or(empty.locator("..")).first());
});

test("creates a vector search endpoint and opens it in a slide-over", async ({ page, request }, testInfo) => {
  qa(testInfo, "ai-vector-search-endpoint", "Create endpoint dialog checks the name, the endpoint lists Online, and its slide-over shows facts and no indexes");
  const s = stamp(testInfo);
  const ws = await freshWorkspace(request, `vsp_${s}`);
  const name = `vse_${s}`;
  await signIn(page, qaAdmin());
  await page.goto(`/w/${ws}/vector-search`);
  await page.getByRole("button", { name: "Create endpoint" }).first().click();
  const dialog = page.getByRole("dialog", { name: "Create vector search endpoint" });
  await dialog.getByLabel("Name").fill("bad name!");
  await dialog.getByRole("button", { name: "Create", exact: true }).click();
  await expect(dialog.getByText("Use letters, digits, dot, dash or underscore (up to 64).")).toBeVisible();
  await dialog.getByLabel("Name").fill(name);
  await dialog.getByRole("button", { name: "Create", exact: true }).click();
  await expect(dialog).toBeHidden();

  const table = page.getByRole("table", { name: "Vector search endpoints" });
  const row = table.getByRole("row").filter({ hasText: name });
  await expect(row).toContainText("Online", { timeout: 30_000 });
  await row.getByRole("button", { name }).click();
  await expect(page).toHaveURL(new RegExp(`[?&]endpoint=${name}`));
  const panel = page.getByRole("dialog", { name });
  await expect(panel).toContainText("Vector search endpoint");
  await expect(panel).toContainText("CAN_MANAGE");
  await expect(panel.getByText("No indexes")).toBeVisible();
  await qaShot(page, testInfo, "ai-vector-search-endpoint", panel);

  await panel.getByRole("button", { name: "Close panel" }).click();
  await expect(panel).toBeHidden();
  await expect(page).not.toHaveURL(/endpoint=/);
});

test("creates an index from a catalog table and queries it through the AI gateway", async ({ page, request }, testInfo) => {
  qa(testInfo, "ai-vector-search-index", "Create index slide-over builds an index on an endpoint; its page shows status and a query returns results");
  test.setTimeout(120_000);
  const provider = await startFakeProvider();
  try {
    const s = stamp(testInfo);
    const ws = await freshWorkspace(request, `vsi_${s}`);
    const catalog = await sourceTable(request, ws, s);
    const endpoint = `vse_${s}`;
    const embedder = `emb_${s}`;
    await providerConnection(request, ws, `emb_${s}`, provider.baseUrl);
    await externalEndpoint(request, ws, embedder, `emb_${s}`, "embeddings");
    await endpointReady(request, ws, embedder);
    await ai(request, ws, "POST", "/1.0/lake/vector-search/endpoints", { name: endpoint });

    await signIn(page, qaAdmin());
    await page.goto(`/w/${ws}/vector-search?endpoint=${endpoint}`);
    const panel = page.getByRole("dialog", { name: endpoint });
    await panel.getByRole("button", { name: "Create index" }).click();
    const editor = page.getByRole("dialog", { name: "Create vector index" });
    await expect(editor.getByRole("combobox", { name: "Vector search endpoint" })).toContainText(endpoint);
    await editor.getByRole("button", { name: "Create", exact: true }).click();
    await expect(editor.getByText("Pick the source table.")).toBeVisible();

    await pick(page, editor.getByRole("combobox", { name: "Index location catalog" }), catalog);
    await pick(page, editor.getByRole("combobox", { name: "Index location schema" }), "raw");
    await editor.getByLabel("Index name").fill("docs_idx");
    await pick(page, editor.getByRole("combobox", { name: "Source table catalog" }), catalog);
    await pick(page, editor.getByRole("combobox", { name: "Source table schema" }), "raw");
    await pick(page, editor.getByRole("combobox", { name: "Source table table" }), "docs");
    await pick(page, editor.getByRole("combobox", { name: "Primary key" }), /^id \(/);
    await pick(page, editor.getByRole("combobox", { name: "Text column" }), /^region \(/);
    await pick(page, editor.getByRole("combobox", { name: "Embedding endpoint" }), embedder);
    await editor.getByRole("button", { name: "Create", exact: true }).click();

    const index = `${catalog}.raw.docs_idx`;
    await expect(page).toHaveURL(new RegExp(`/w/${ws}/vector-search/indexes/${index.replaceAll(".", "\\.")}$`));
    await expect(page.getByRole("heading", { name: index, level: 1 })).toBeVisible();
    await expect(page.getByText(`Endpoint ${endpoint}`)).toBeVisible();
    await expect(page.getByText("Online").first()).toBeVisible({ timeout: 60_000 });

    await page.getByLabel("Query text").fill("refunds");
    await page.getByRole("button", { name: "Search", exact: true }).click();
    const results = card(page, "Results");
    await expect(results).toContainText("0 rows, nearest first.", { timeout: 30_000 });
    await expect(results.getByText("No rows matched.")).toBeVisible();
    expect(provider.calls.some((c) => c.path === "/v1/embeddings")).toBe(true);
    await qaShot(page, testInfo, "ai-vector-search-index", results);
  } finally {
    await provider.close();
  }
});

test("a failing index query and a missing index show inline errors", async ({ page, request }, testInfo) => {
  qa(testInfo, "ai-vector-search-index-error", "Index query shows an inline error when its embedding provider is unreachable; a missing index shows Not found");
  const s = stamp(testInfo);
  const ws = await freshWorkspace(request, `vsx_${s}`);
  const catalog = await sourceTable(request, ws, s);
  const endpoint = `vse_${s}`;
  await providerConnection(request, ws, `down_${s}`, UNREACHABLE_BASE_URL);
  await externalEndpoint(request, ws, `down_${s}`, `down_${s}`, "embeddings");
  await ai(request, ws, "POST", "/1.0/lake/vector-search/endpoints", { name: endpoint });
  const index = `${catalog}.raw.docs_idx`;
  await ai(request, ws, "POST", "/1.0/lake/vector-search/indexes", {
    name: index,
    endpoint_name: endpoint,
    source_table: `${catalog}.raw.docs`,
    primary_key: "id",
    embedding_source_column: "region",
    embedding_endpoint: `down_${s}`,
  });

  await signIn(page, qaAdmin());
  await page.goto(`/w/${ws}/vector-search/indexes/${index}`);
  await expect(page.getByRole("heading", { name: index, level: 1 })).toBeVisible();
  await page.getByRole("button", { name: "Search", exact: true }).click();
  await expect(page.getByText("Type what to search for.")).toBeVisible();
  await page.getByLabel("Query text").fill("refunds");
  await page.getByRole("button", { name: "Search", exact: true }).click();
  // An unreachable embedding provider is a 503 TEMPORARILY_UNAVAILABLE with a fixed message.
  const alert = page.getByRole("alert").filter({ hasText: "Temporarily unavailable" });
  await expect(alert).toBeVisible({ timeout: 30_000 });
  await expect(card(page, "Results")).toHaveCount(0);
  await qaShot(page, testInfo, "ai-vector-search-index-error", alert);

  await page.goto(`/w/${ws}/vector-search/indexes/${catalog}.raw.nope`);
  await expect(page.getByRole("alert").or(page.getByText(/not found/i)).first()).toBeVisible();
});

import { expect, test } from "@playwright/test";
import { createTable, qaAdmin } from "./helpers";
import { signIn } from "./admin-setup";
import { qa, qaShot } from "./qa";
import { ai, endpointReady, externalEndpoint, freshWorkspace, providerConnection, stamp, startFakeProvider } from "./qa-ai";

// Metric views (phase 15, P15a) and the jobs AI usage card (phase 14, P14c)
// over the real dev stack, in fresh QA-tenant workspaces: a metric view
// drafted from a table's columns and created as its owner; and a SQL job
// calling ai_gen through the workspace's chat default (a fake provider on
// loopback) whose run detail shows the AI function counts.

test.setTimeout(240_000);

test("Create metric view drafts a definition from the table and creates it", async ({ page, request }, testInfo) => {
  qa(testInfo, "metric-views", "Create metric view on a table: definition drafted from the columns and validated live; Create opens the metric view's page with its dimensions and measures");
  const s = stamp(testInfo);
  const ws = await freshWorkspace(request, `amv_${s}`);
  const catalog = `mv_${s}`;
  await ai(request, ws, "POST", "/2.1/unity-catalog/catalogs", { name: catalog });
  await ai(request, ws, "POST", "/2.1/unity-catalog/schemas", { name: "sales", catalog_name: catalog });
  await createTable(request, qaAdmin(), catalog, "sales", "orders");

  await signIn(page, qaAdmin());
  await page.goto(`/w/${ws}/catalog/${catalog}/sales/orders`);
  await expect(page.getByRole("heading", { name: "orders", level: 1 })).toBeVisible({ timeout: 60_000 });
  await page.getByRole("button", { name: "Create metric view" }).click();
  const dialog = page.getByRole("dialog", { name: "Create metric view" });
  await expect(dialog.getByRole("textbox", { name: "Name" })).toHaveValue("orders_metrics");
  await expect(dialog.getByRole("textbox", { name: "Metric view definition" })).not.toBeEmpty();
  await expect(dialog.getByText(/^Valid - \d+ dimensions?, \d+ measures?\./)).toBeVisible({ timeout: 30_000 });
  await qaShot(page, testInfo, "metric-views-create", dialog);
  await dialog.getByRole("button", { name: "Create", exact: true }).click();

  await expect(page).toHaveURL(new RegExp(`/catalog/${catalog}/sales/orders_metrics`), { timeout: 30_000 });
  await expect(page.getByRole("heading", { name: "orders_metrics", level: 1 })).toBeVisible({ timeout: 30_000 });
  const stored = await ai(request, ws, "GET", `/2.1/unity-catalog/metric-views/${catalog}.sales.orders_metrics`);
  expect(JSON.stringify(stored)).toContain(`${catalog}.sales.orders`);
  await qaShot(page, testInfo, "metric-views", page.getByRole("main"));
});

test("a SQL job calling ai_gen shows the AI function counts on its run", async ({ page, request }, testInfo) => {
  qa(testInfo, "jobs-ai-usage", "SQL job with ai_gen over the workspace's chat default: the run detail shows the AI functions card (rows, row errors, calls, tokens)");
  const provider = await startFakeProvider();
  try {
    const s = stamp(testInfo);
    const ws = await freshWorkspace(request, `aju_${s}`);
    const endpoint = `chat_${s}`;
    await providerConnection(request, ws, `p_${s}`, provider.baseUrl);
    await externalEndpoint(request, ws, endpoint, `p_${s}`);
    await endpointReady(request, ws, endpoint);
    const me = await ai(request, ws, "GET", "/1.0/lake/me");
    await ai(request, ws, "PUT", `/1.0/lake/workspaces/${me.workspace_id}/ai-functions`, { chat_endpoint: endpoint, embedding_endpoint: null, task_endpoints: {} });
    const catalog = `aj_${s}`;
    await ai(request, ws, "POST", "/2.1/unity-catalog/catalogs", { name: catalog });
    await ai(request, ws, "POST", "/2.1/unity-catalog/schemas", { name: "sales", catalog_name: catalog });
    const sql = "CREATE TABLE lake.sales.answers AS SELECT q, ai_gen(q) AS a FROM (VALUES ('one'), ('two')) AS t(q)";
    const job = await ai(request, ws, "POST", "/1.0/lake/jobs", { kind: "sql", payload: { catalog, sql } });
    await expect
      .poll(async () => (await ai(request, ws, "GET", `/1.0/lake/jobs/${job.id}`)).status, { timeout: 180_000, intervals: [2000] })
      .toMatch(/^(succeeded|failed)$/);
    const done = await ai(request, ws, "GET", `/1.0/lake/jobs/${job.id}`);
    expect(done.status, JSON.stringify(done.error ?? done)).toBe("succeeded");
    expect(done.ai_usage?.rows).toBe(2);

    await signIn(page, qaAdmin());
    await page.goto(`/w/${ws}/jobs`);
    await expect(page.getByRole("heading", { name: "Jobs", level: 1 })).toBeVisible({ timeout: 30_000 });
    const row = page.getByRole("row", { name: /SQL/ }).first();
    await expect(row.getByText("Succeeded")).toBeVisible({ timeout: 60_000 });
    await row.click();
    const panel = page.getByRole("dialog", { name: /SQL run/ });
    const card = panel.locator("section").filter({ has: page.getByRole("heading", { name: "AI functions", exact: true }) });
    await expect(card).toBeVisible({ timeout: 30_000 });
    for (const label of ["Rows", "Row errors", "Calls", "Tokens"]) await expect(card.getByText(label, { exact: true })).toBeVisible();
    // The Calls hint fits its tile in the narrow run panel (not cut to "retries includ...").
    const hint = card.getByText("incl. retries", { exact: true });
    await expect(hint).toBeVisible();
    expect(await hint.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    await qaShot(page, testInfo, "jobs-ai-usage", card);
    expect(provider.calls.filter((c) => c.path === "/v1/chat/completions").length).toBeGreaterThan(0);
  } finally {
    await provider.close();
  }
});

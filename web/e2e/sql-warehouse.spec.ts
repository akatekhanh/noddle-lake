import { expect, test, type APIRequestContext, type Page, type TestInfo } from "@playwright/test";
import { signIn } from "./admin-setup";
import { qaAdmin } from "./helpers";
import { qa, qaShot } from "./qa";
import { createCompute, createWorkspace, runSqlJob, startCompute, uniqueSuffix, workspaceWithCatalog } from "./qa-workloads";

// The SQL editor on a SQL warehouse over the real dev stack: statements go
// from the browser to the query gateway with a data token, run on DuckDB as
// the caller and come back as a grid; a slow one is cancelled; refusals and
// engine errors read inline.

test.setTimeout(240_000);

/** A slow read-only statement: a recursive CTE needs no table or table function. */
const SLOW = "WITH RECURSIVE r(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM r WHERE n < 500000000) SELECT count(*) AS c FROM r";

async function openEditor(page: Page, workspace: string, warehouse: string) {
  await page.goto(`/w/${workspace}/sql`);
  // next dev may recompile the route first.
  await expect(page.getByRole("heading", { name: "SQL", level: 1 })).toBeVisible({ timeout: 30_000 });
  await expect(page.getByRole("combobox", { name: "Warehouse" })).toContainText(warehouse);
  return page.getByLabel("SQL", { exact: true });
}

async function warehouseOnly(request: APIRequestContext, testInfo: TestInfo, page: Page) {
  const admin = qaAdmin();
  const suffix = uniqueSuffix(testInfo);
  const workspace = `wq_${suffix}`;
  await createWorkspace(request, admin, workspace);
  const warehouse = await createCompute(request, admin, workspace, `wh_${suffix}`, "sql_warehouse");
  await startCompute(request, admin, workspace, warehouse.id);
  await signIn(page, admin);
  return { workspace, warehouse };
}

test("a statement on a stopped warehouse starts it and fills the results grid", async ({ page, request }, testInfo) => {
  qa(testInfo, "sql-warehouse-run", "A SELECT on a SQL warehouse returns its rows in the grid, NULL marked, with the row count");
  const admin = qaAdmin();
  const suffix = uniqueSuffix(testInfo);
  const workspace = `wq_${suffix}`;
  const catalog = `c_${suffix}`;
  await workspaceWithCatalog(request, admin, workspace, catalog);
  await runSqlJob(request, admin, workspace, catalog, "CREATE TABLE lake.sales.orders AS SELECT * FROM (VALUES (1, 'eu'), (2, 'us'), (3, NULL)) AS t(id, region)");
  const warehouse = await createCompute(request, admin, workspace, `wh_${suffix}`, "sql_warehouse");
  await signIn(page, admin);

  const editor = await openEditor(page, workspace, warehouse.name);
  await expect(page.getByText("Stopped. Your first statement starts it")).toBeVisible();
  // The Catalog / Schema defaults through the searchable picker: the QA tenant holds more than one
  // page (50) of fixture catalogs from earlier runs, so the search has to load further pages to find it.
  const catalogPicker = page.getByRole("combobox", { name: "Catalog" });
  await catalogPicker.click();
  await catalogPicker.fill(catalog);
  const found = page.getByRole("option", { name: catalog, exact: true });
  await expect(found).toBeVisible({ timeout: 30_000 });
  qa(testInfo, "sql-catalog-picker", "The Catalog default is a searchable picker that loads further catalog pages until the search finds one past the first 50");
  await qaShot(page, testInfo, "sql-catalog-picker", [catalogPicker, page.getByRole("listbox", { name: "Catalog" })]);
  await found.click();
  await expect(catalogPicker).toHaveValue(catalog);
  const schemaPicker = page.getByRole("combobox", { name: "Schema" });
  await schemaPicker.click();
  await page.getByRole("option", { name: "sales", exact: true }).click();
  await expect(schemaPicker).toHaveValue("sales");
  await editor.fill("SELECT id, region FROM orders ORDER BY id");
  await page.getByRole("button", { name: "Run", exact: true }).click();

  const grid = page.getByRole("table", { name: "Query results" });
  await expect(grid.getByRole("cell", { name: "eu", exact: true })).toBeVisible({ timeout: 90_000 });
  await expect(grid.getByRole("cell", { name: "NULL", exact: true })).toBeVisible();
  await expect(page.getByRole("status").filter({ hasText: /^3 rows in/ })).toBeVisible();
  await expect(page.getByRole("combobox", { name: "Warehouse" })).toContainText("running", { timeout: 30_000 });
  await qaShot(page, testInfo, "sql-warehouse-run", grid);
});

test("a slow statement is cancelled from the editor", async ({ page, request }, testInfo) => {
  qa(testInfo, "sql-warehouse-cancel", "Cancel stops a running statement and the results say it was cancelled with no rows");
  const { workspace, warehouse } = await warehouseOnly(request, testInfo, page);

  const editor = await openEditor(page, workspace, warehouse.name);
  await editor.fill(SLOW);
  await page.getByRole("button", { name: "Run", exact: true }).click();
  await expect(page.getByRole("status").filter({ hasText: /^Running - / })).toBeVisible({ timeout: 30_000 });
  await page.getByRole("button", { name: "Cancel", exact: true }).click();

  const cancelled = page.getByRole("status").filter({ hasText: /^Cancelled after/ });
  await expect(cancelled).toBeVisible({ timeout: 30_000 });
  await expect(cancelled).toContainText("No rows were returned.");
  await expect(page.getByRole("button", { name: "Cancel", exact: true })).toBeHidden();
  await qaShot(page, testInfo, "sql-warehouse-cancel", cancelled);
});

test("refusals and engine errors show inline in the results", async ({ page, request }, testInfo) => {
  qa(testInfo, "sql-warehouse-error", "A write is refused as read-only and a failing cast shows the engine's error inline");
  const { workspace, warehouse } = await warehouseOnly(request, testInfo, page);

  const editor = await openEditor(page, workspace, warehouse.name);
  await editor.fill("DELETE FROM lake.sales.orders");
  await editor.press("ControlOrMeta+Enter");
  await expect(page.getByRole("alert").filter({ hasText: "read-only" })).toBeVisible({ timeout: 30_000 });

  await editor.fill("SELECT CAST('not a number' AS INTEGER) AS n");
  await editor.press("ControlOrMeta+Enter");
  const alert = page.getByRole("alert").filter({ hasText: /not a number|Conversion|convert/i });
  await expect(alert).toBeVisible({ timeout: 30_000 });
  await expect(page.getByRole("table", { name: "Query results" })).toBeHidden();
  await qaShot(page, testInfo, "sql-warehouse-error", alert);
});

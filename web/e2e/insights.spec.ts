import { expect, test, type APIRequestContext, type Page, type TestInfo } from "@playwright/test";
import { signIn } from "./admin-setup";
import { qaAdmin } from "./helpers";
import { qa, qaShot } from "./qa";
import { createCompute, gateway, runSqlJob, startCompute, uniqueSuffix, workspaceWithCatalog } from "./qa-workloads";

// Query insights over the real dev stack: statements run on a warehouse
// through the query gateway (as the SQL editor does) show up in the
// workspace's query history (M1: no text), and one opens in the slide-over
// whose text and profile come from the data plane (M2).

test.setTimeout(240_000);

type Ran = { workspace: string; catalog: string; warehouse: string; ok: string; failed: string };

/** A workspace with a table and a running warehouse, one succeeded and one failed statement on it. */
async function ranStatements(request: APIRequestContext, testInfo: TestInfo, page: Page): Promise<Ran> {
  const admin = qaAdmin();
  const suffix = uniqueSuffix(testInfo);
  const workspace = `wi_${suffix}`;
  const catalog = `c_${suffix}`;
  await workspaceWithCatalog(request, admin, workspace, catalog);
  await runSqlJob(request, admin, workspace, catalog, "CREATE TABLE lake.sales.orders AS SELECT * FROM (VALUES (1, 'eu'), (2, 'us')) AS t(id, region)");
  const warehouse = await createCompute(request, admin, workspace, `wh_${suffix}`, "sql_warehouse");
  await startCompute(request, admin, workspace, warehouse.id);
  const run = async (statement: string) => {
    const response = await gateway(request, admin, workspace, "POST", "/1.0/lake/statements", {
      warehouse_id: warehouse.id,
      statement,
      catalog,
      schema: "sales",
      wait_seconds: 30,
    });
    expect(response.status(), await response.text()).toBe(200);
    return (await response.json()) as { statement_id: string; status: string };
  };
  const ok = await run("SELECT region, count(*) AS n FROM orders GROUP BY region");
  expect(ok.status).toBe("succeeded");
  const failed = await run("SELECT CAST(region AS INTEGER) AS n FROM orders");
  expect(failed.status).toBe("failed");
  await signIn(page, admin);
  return { workspace, catalog, warehouse: warehouse.name, ok: ok.statement_id, failed: failed.statement_id };
}

test("query history lists the statements run on a warehouse, with the failed one under Failed", async ({ page, request }, testInfo) => {
  qa(testInfo, "insights-history", "History lists the caller's two warehouse statements (succeeded and failed) with their table; Failed keeps only the failed one");
  const ran = await ranStatements(request, testInfo, page);
  const table = `${ran.catalog}.sales.orders`;

  await page.goto(`/w/${ran.workspace}/insights`);
  await expect(page.getByRole("heading", { name: "Query insights", level: 1 })).toBeVisible();
  const history = page.getByRole("table", { name: "Query history" });
  const rows = history.getByRole("row").filter({ hasText: table });
  await expect(rows).toHaveCount(2, { timeout: 30_000 });
  await expect(rows.filter({ hasText: "Succeeded" })).toHaveCount(1);
  await expect(rows.filter({ hasText: "Failed" })).toHaveCount(1);
  await expect(rows.first()).toContainText("SQL editor");
  await qaShot(page, testInfo, "insights-history", history);

  await page.getByRole("tab", { name: "Failed" }).click();
  const failed = page.getByRole("table", { name: "Query history" }).getByRole("row").filter({ hasText: table });
  await expect(failed).toHaveCount(1);
  await expect(failed).toContainText("Failed");
});

test("a history entry opens with its text and profile from the data plane", async ({ page, request }, testInfo) => {
  qa(testInfo, "insights-detail", "A history row opens a slide-over with the statement id, and Profile shows its text from the data plane");
  const ran = await ranStatements(request, testInfo, page);

  await page.goto(`/w/${ran.workspace}/insights?status=succeeded`);
  const row = page.getByRole("table", { name: "Query history" }).getByRole("row").filter({ hasText: `${ran.catalog}.sales.orders` });
  await expect(row).toHaveCount(1, { timeout: 30_000 });
  await row.click();

  const panel = page.getByRole("dialog", { name: /^SELECT by / });
  await expect(panel.getByText(ran.ok, { exact: true })).toBeVisible();
  await expect(panel.getByText(ran.warehouse).first()).toBeVisible();
  await panel.getByRole("button", { name: "Profile" }).click();
  const text = panel.getByLabel("Statement text");
  await expect(text).toContainText("GROUP BY region", { timeout: 30_000 });
  await qaShot(page, testInfo, "insights-detail", panel);
});

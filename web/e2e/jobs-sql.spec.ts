import { expect, test } from "@playwright/test";
import { qaAdmin } from "./helpers";
import { areaShot, signIn, workspaceWithSchema } from "./workloads";
import { qa, qaShot } from "./qa";

// Smoke over the real dev stack with a connected lake-agent, the query
// gateway and ClickHouse: a SQL job creates and fills a table, a mart copies
// it into the serving engine (Marts area), and the SQL editor queries the
// mart from the browser through the gateway. Runs once per project (desktop, mobile).
const CREATE = [
  "CREATE TABLE lake.sales.orders AS",
  "SELECT * FROM (VALUES (1, 'eu', 10.5), (2, NULL, 20.25), (3, 'us', 7.0)) AS t(id, region, amount)",
].join("\n");

test("a SQL job fills a table that a mart serves to the SQL area", async ({ page, request }, testInfo) => {
  qa(testInfo, "jobs-sql-marts", "SQL job succeeds, a mart serves the table, the SQL area queries it through the gateway");
  test.setTimeout(240_000);
  const admin = qaAdmin();
  const suffix = `${testInfo.project.name}_${Date.now().toString(36)}`;
  const workspace = `ws_${suffix}`;
  const catalog = `c_${suffix}`;
  await workspaceWithSchema(request, admin, workspace, catalog, "sales");
  await signIn(page, admin);

  // Jobs: submit a SQL job that creates and fills a table.
  await page.goto(`/w/${workspace}/jobs`);
  await expect(page.getByRole("heading", { name: "Jobs", level: 1 })).toBeVisible();
  await page.getByRole("button", { name: "Submit SQL job" }).first().click();
  const dialog = page.getByRole("dialog", { name: "Submit SQL job" });
  await dialog.getByRole("combobox", { name: "Catalog" }).click();
  await page.getByRole("option", { name: catalog }).click();
  await dialog.getByLabel("SQL").fill(CREATE);
  await areaShot(page, testInfo, "jobs", "01-submit");
  await dialog.getByRole("button", { name: "Submit" }).click();
  await expect(page.getByText("Job queued.", { exact: true })).toBeVisible();
  await areaShot(page, testInfo, "jobs", "02-queued");

  // Watch it go to succeeded (the list polls while it is active).
  const row = page.getByRole("row", { name: /SQL/ });
  await expect(row.getByText("Succeeded")).toBeVisible({ timeout: 120_000 });
  await areaShot(page, testInfo, "jobs", "03-succeeded");

  // Run detail in the slide-over: timeline, facts, SQL; then the ACL.
  await row.click();
  const panel = page.getByRole("dialog", { name: /SQL run/ });
  await expect(panel.getByRole("list", { name: "State timeline" })).toBeVisible();
  await expect(panel.getByText("Attempt 1 of 3", { exact: false }).first()).toBeVisible();
  await areaShot(page, testInfo, "jobs", "04-run-detail");
  await panel.getByRole("tab", { name: "Permissions" }).click();
  await expect(panel.getByRole("cell", { name: "IS_OWNER" })).toBeVisible();
  await areaShot(page, testInfo, "jobs", "05-run-permissions");
  await page.keyboard.press("Escape");

  // Marts: create a mart from that table and wait for its copy job.
  await page.goto(`/w/${workspace}/marts`);
  await expect(page.getByRole("heading", { name: "Marts", level: 1 })).toBeVisible();
  await page.getByRole("button", { name: "Create mart" }).click();
  const create = page.getByRole("dialog", { name: "Create mart" });
  await create.getByRole("combobox", { name: "Source catalog" }).click();
  await page.getByRole("option", { name: catalog }).click();
  await create.getByRole("combobox", { name: "Source schema" }).click();
  await page.getByRole("option", { name: "sales" }).click();
  await create.getByRole("combobox", { name: "Source table" }).click();
  await page.getByRole("option", { name: "orders" }).click();
  await expect(create.getByLabel("Mart name")).toHaveValue("orders");
  await areaShot(page, testInfo, "marts", "01-create-mart");
  await create.getByRole("button", { name: "Create" }).click();
  const detail = page.getByRole("dialog", { name: "orders" });
  await expect(detail.getByText("Succeeded")).toBeVisible({ timeout: 120_000 });
  await areaShot(page, testInfo, "marts", "02-mart-served");

  // Query it in the SQL editor: rows come from the gateway, NULL shown as a marker.
  await detail.getByRole("button", { name: "Query in SQL editor" }).click();
  await expect(page.getByRole("heading", { name: "SQL", level: 1 })).toBeVisible();
  const grid = page.getByRole("table", { name: "Query results" });
  await expect(grid.getByRole("cell", { name: "eu" })).toBeVisible({ timeout: 30_000 });
  await expect(grid.getByRole("cell", { name: "NULL" })).toBeVisible();
  await expect(page.getByRole("status").filter({ hasText: "3 rows" })).toBeVisible();
  await areaShot(page, testInfo, "sql", "03-results");
  await qaShot(page, testInfo, "jobs-sql-marts", grid);

  // Ctrl+Enter runs an edited query; a non-SELECT is refused with the gateway's reason.
  const editor = page.getByLabel("SQL", { exact: true });
  await editor.fill("SELECT id, amount FROM orders WHERE amount > 8 ORDER BY id");
  await editor.press("ControlOrMeta+Enter");
  await expect(page.getByRole("status").filter({ hasText: "2 rows" })).toBeVisible();
  await editor.fill("DROP TABLE orders");
  await editor.press("ControlOrMeta+Enter");
  await expect(page.getByRole("alert").filter({ hasText: "could not run" })).toContainText("only SELECT");
  await areaShot(page, testInfo, "sql", "04-gateway-error");

  // The mart copy shows up under Jobs too.
  await page.goto(`/w/${workspace}/jobs`);
  await expect(page.getByRole("row", { name: /Mart copy/ })).toBeVisible();
  await areaShot(page, testInfo, "jobs", "06-runs-with-copy");
});

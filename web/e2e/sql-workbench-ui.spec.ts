import { expect, test, type Page } from "@playwright/test";
import { qa, qaShot } from "./qa";
import { at, signInPersona, useWorkspaceHost } from "./workspace-host";

// The SQL workbench and the catalog list against the dev stack's seeded
// personas (dev/seed-personas.sh): data-engineer in workspace analytics,
// warehouse analytics-wh, table demo.sales.orders. Read-only statements
// only; the first one may start the warehouse.

test.setTimeout(240_000);

const TYPES =
  "SELECT 1 AS id, CAST(2.5 AS DECIMAL(4,2)) AS amount, 'eu' AS region, TIMESTAMP '2026-01-01 10:00:00' AS created_at, " +
  "true AS paid, [1, 2] AS tags, {'k': 1} AS attrs, NULL AS note, repeat('long text ', 30) AS body";

async function openSql(page: Page) {
  await page.goto(at("/sql"));
  await expect(page.getByRole("heading", { name: "SQL", level: 1 })).toBeVisible({ timeout: 30_000 });
  await expect(page.getByRole("combobox", { name: "Warehouse" })).toContainText("analytics-wh", { timeout: 30_000 });
  const editor = page.getByLabel("SQL", { exact: true });
  await editor.fill("");
  return editor;
}

async function runAndWait(page: Page) {
  await page.getByLabel("SQL", { exact: true }).press("Control+Enter");
  await expect(page.getByRole("table", { name: "Query results" })).toBeVisible({ timeout: 120_000 });
}

test.beforeEach(async ({ page, request, baseURL }) => {
  await useWorkspaceHost(request, baseURL);
  await signInPersona(page, "data-engineer");
});

test("the result grid shows typed columns, row numbers, NULL markers and run stats", async ({ page }, testInfo) => {
  qa(testInfo, "sql-ui-grid", "Type icons per column, row numbers, NULL chip, right-aligned numbers, stats line with export menus");
  const editor = await openSql(page);
  await editor.fill(TYPES);
  await runAndWait(page);
  const grid = page.getByRole("table", { name: "Query results" });
  await expect(grid.getByRole("cell", { name: "NULL", exact: true })).toBeVisible();
  await expect(grid.getByText("Number: INTEGER")).toBeAttached();
  await expect(page.getByRole("status").filter({ hasText: /^1 row in/ })).toBeVisible();
  await expect(page.getByText("9 columns")).toBeVisible();
  await qaShot(page, testInfo, "sql-ui-grid", [page.getByText("9 columns"), grid]);
});

test("the seeded orders table runs on the warehouse", async ({ page }, testInfo) => {
  qa(testInfo, "sql-ui-orders", "select * from demo.sales.orders limit 10 returns its rows on analytics-wh");
  const editor = await openSql(page);
  await editor.fill("select * from demo.sales.orders limit 10");
  await runAndWait(page);
  const grid = page.getByRole("table", { name: "Query results" });
  await expect(grid.getByRole("rowheader", { name: "1", exact: true })).toBeVisible();
  await qaShot(page, testInfo, "sql-ui-orders", grid);
});

test("a cell opens its full value in the slide-over", async ({ page }, testInfo) => {
  qa(testInfo, "sql-ui-value", "Selecting a cell shows it in the selection bar; Open value shows the full text in the right slide-over");
  const editor = await openSql(page);
  await editor.fill(TYPES);
  await runAndWait(page);
  const grid = page.getByRole("table", { name: "Query results" });
  await grid.getByRole("cell", { name: /^long text/ }).click();
  await expect(page.getByText("body, row 1")).toBeVisible();
  await page.getByRole("button", { name: "Open value" }).click();
  const panel = page.getByRole("dialog", { name: "body" });
  await expect(panel).toContainText("long text long text");
  await qaShot(page, testInfo, "sql-ui-value", panel);
});

test("names complete from the catalog while typing", async ({ page }, testInfo) => {
  qa(testInfo, "sql-ui-complete", "Typing a dotted name lists schemas, tables and columns from the catalog; Enter inserts one");
  const editor = await openSql(page);
  await editor.click();
  await page.keyboard.type("select * from demo.", { delay: 20 });
  const list = page.getByRole("listbox", { name: "Suggestions" });
  await expect(list.getByRole("option", { name: /sales/ })).toBeVisible({ timeout: 30_000 });
  // demo has more than one schema: narrow to sales before accepting.
  await page.keyboard.type("sa", { delay: 20 });
  await expect(list.getByRole("option").first()).toContainText("sales");
  await page.keyboard.press("Enter");
  await page.keyboard.type(".", { delay: 20 });
  await expect(list.getByRole("option", { name: /orders/ })).toBeVisible({ timeout: 30_000 });
  await page.keyboard.press("Enter");
  await expect(editor).toHaveValue("select * from demo.sales.orders");
  await page.keyboard.type(" o where o.re", { delay: 20 });
  await expect(list.getByRole("option", { name: /region/ })).toBeVisible({ timeout: 30_000 });
  await qaShot(page, testInfo, "sql-ui-complete", [editor, list]);
});

test("several statements: the one at the cursor runs, and engine errors read plainly", async ({ page }, testInfo) => {
  qa(testInfo, "sql-ui-statements", "With several statements the gutter marks the one at the cursor and Cmd/Ctrl+Enter runs only it; an engine error shows a short title and Copy error");
  const editor = await openSql(page);
  await editor.fill("SELECT 1 AS first;\nSELECT * FROM demo.sales.no_such_table;\nSELECT 3 AS third");
  // fill() leaves the caret at the end (statement 3); one line up is statement 2.
  await editor.focus();
  await page.keyboard.press("End");
  await page.keyboard.press("ArrowUp");
  await expect(page.getByText("Statement 2 of 3.")).toBeVisible();
  await page.keyboard.press("Control+Enter");
  const alert = page.getByRole("alert");
  await expect(alert).toBeVisible({ timeout: 120_000 });
  await expect(alert).not.toContainText("DB::Exception");
  await expect(alert).not.toContainText("LINE 1");
  await expect(page.getByRole("button", { name: "Copy error" })).toBeVisible();
  await qaShot(page, testInfo, "sql-ui-statements", [editor, alert]);
});

test("the catalog list loads a page at a time", async ({ page }, testInfo) => {
  qa(testInfo, "sql-ui-catalog-paging", "The workspace Catalog page lists catalogs 50 per request (max_results=50) and counts the loaded rows");
  const requests: string[] = [];
  page.on("request", (request) => {
    if (/\/api\/2\.1\/unity-catalog\/catalogs\?/.test(request.url())) requests.push(request.url());
  });
  await page.goto(at("/catalog"));
  await expect(page.getByRole("heading", { name: "Catalog", level: 1 })).toBeVisible({ timeout: 30_000 });
  // The dev DB holds ~1.5k test catalogs the persona may not browse: the first pages can hold none of its own.
  const more = page.getByRole("button", { name: "Load more", exact: true });
  await expect(more).toBeVisible({ timeout: 60_000 });
  expect(requests.length).toBeGreaterThan(0);
  for (const url of requests) expect(new URL(url).searchParams.get("max_results")).toBe("50");
  const tiles = page.getByText("Catalogs", { exact: true }).first().locator("..");
  await qaShot(page, testInfo, "sql-ui-catalog-paging", [tiles, more]);
});

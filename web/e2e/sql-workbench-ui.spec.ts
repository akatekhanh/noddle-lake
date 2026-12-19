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

/**
 * CodeMirror ignores Enter on a completion list updated less than its
 * interactionDelay (75 ms) ago - the key then types a newline - and every
 * keystroke re-queries the catalog-backed source: let the list settle first.
 */
async function settled(page: Page) {
  await page.waitForTimeout(250);
}

async function runAndWait(page: Page) {
  await page.getByLabel("SQL", { exact: true }).press("ControlOrMeta+Enter");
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
  await settled(page);
  await page.keyboard.press("Enter");
  await page.keyboard.type(".", { delay: 20 });
  await expect(list.getByRole("option", { name: /orders/ })).toBeVisible({ timeout: 30_000 });
  // Narrow as for the schema, then accept the settled list.
  await page.keyboard.type("or", { delay: 20 });
  await expect(list.getByRole("option").first()).toContainText("orders");
  await settled(page);
  await page.keyboard.press("Enter");
  await expect(editor).toHaveText("select * from demo.sales.orders");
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
  await page.keyboard.press("ControlOrMeta+Enter");
  const alert = page.getByRole("alert");
  await expect(alert).toBeVisible({ timeout: 120_000 });
  await expect(alert).not.toContainText("DB::Exception");
  await expect(alert).not.toContainText("LINE 1");
  await expect(page.getByRole("button", { name: "Copy error" })).toBeVisible();
  await qaShot(page, testInfo, "sql-ui-statements", [editor, alert]);
});

test("the catalog list loads a page at a time", async ({ page }, testInfo) => {
  qa(testInfo, "sql-ui-catalog-paging", "The workspace Catalog page lists catalogs 50 per request (max_results=50), Load more only when the server has a next page, and counts the loaded rows");
  // Lists are trimmed to what the caller may browse (architecture.yaml#web_app.access_cues): admin (metastore
  // admin) sees the most catalogs of the personas.
  await signInPersona(page, "admin");
  const pages: { url: string; next: boolean }[] = [];
  page.on("response", async (response) => {
    if (!/\/api\/2\.1\/unity-catalog\/catalogs\?/.test(response.url())) return;
    const body = (await response.json().catch(() => ({}))) as { next_page_token?: string };
    pages.push({ url: response.url(), next: Boolean(body.next_page_token) });
  });
  await page.goto(at("/catalog"));
  await expect(page.getByRole("heading", { name: "Catalog", level: 1 })).toBeVisible({ timeout: 30_000 });
  const table = page.getByRole("table", { name: "Catalogs" });
  await expect(table.getByRole("row").nth(1)).toBeVisible({ timeout: 60_000 });
  await expect.poll(() => pages.length).toBeGreaterThan(0);
  for (const { url } of pages) expect(new URL(url).searchParams.get("max_results")).toBe("50");
  await expect(page.getByRole("button", { name: "Load more", exact: true })).toHaveCount(pages.at(-1)!.next ? 1 : 0);
  const tiles = page.getByRole("group", { name: "Catalogs by type" });
  await expect(tiles.getByRole("button", { name: /^Catalogs \d+/ })).toBeVisible();
  await qaShot(page, testInfo, "sql-ui-catalog-paging", [tiles, table]);
});

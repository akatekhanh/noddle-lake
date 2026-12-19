import { expect, test, type Page } from "@playwright/test";
import { isMobile } from "./helpers";
import { qa, qaShot } from "./qa";
import { at, signInPersona, useWorkspaceHost } from "./workspace-host";

// The shared catalog tree (SQL editor side panel and Catalog explorer) and
// the Marts area, against the dev personas: data-engineer in workspace
// analytics, table demo.sales.orders. The dev DB holds many test catalogs,
// so the root level pages with Load more. Read-only: nothing is created.

test.setTimeout(180_000);

test.beforeEach(async ({ page, request, baseURL }) => {
  await useWorkspaceHost(request, baseURL);
  await signInPersona(page, "data-engineer");
});

/** The catalog tree: in place from md up, in the Browse catalog sheet on a phone. */
async function openTree(page: Page, mobile: boolean) {
  if (mobile) await page.getByRole("button", { name: "Browse catalog" }).click();
  const tree = page.getByRole("tree", { name: "Catalog browser" }).last();
  // Loaded: some catalogs, or (when the first pages hold none the persona may browse) Load more.
  await expect(tree.getByRole("treeitem").or(tree.getByRole("button", { name: "Load more catalogs" })).first()).toBeVisible({ timeout: 60_000 });
  return tree;
}

/** The filter box above the tree (a sibling of the tree). */
function filterBox(page: Page) {
  return page.getByRole("searchbox", { name: "Filter catalog tree" }).last();
}

test("the SQL editor's tree shows kinds, columns with types, and inserts names", async ({ page }, testInfo) => {
  qa(testInfo, "sql-ui-tree", "SQL side panel: kind icons, demo > sales > orders with typed columns, Insert puts the full name at the cursor");
  await page.goto(at("/sql"));
  await expect(page.getByRole("heading", { name: "SQL", level: 1 })).toBeVisible({ timeout: 30_000 });
  await expect(page.getByRole("region", { name: "Marts" })).toHaveCount(0);
  const mobile = isMobile(testInfo);
  const tree = await openTree(page, mobile);
  // demo may sit past the first page of the dev DB's many catalogs: a dotted path is looked up and opened.
  await filterBox(page).fill("demo.sales.orders");
  const orders = tree.getByRole("treeitem", { name: "orders", exact: true }).last();
  await expect(orders).toBeVisible({ timeout: 60_000 });
  await orders.click();
  await expect(tree.getByRole("treeitem", { name: "region", exact: true })).toBeVisible();
  await orders.hover();
  await qaShot(page, testInfo, "sql-ui-tree", tree);
  await orders.getByRole("button", { name: "Insert demo.sales.orders" }).click();
  await expect(page.getByLabel("SQL", { exact: true })).toHaveText(/demo\.sales\.orders/);
});

test("the tree pages the root level and keeps the system catalog last", async ({ page }, testInfo) => {
  qa(testInfo, "sql-ui-tree-paging", "The tree loads catalogs 50 at a time (Load more only when the server has a next page); the System section comes last");
  // Catalog lists are trimmed to what the caller may browse (architecture.yaml#web_app.access_cues), so the
  // personas no longer see the dev DB's ~1.5k test catalogs: admin (metastore admin) sees the most, with system.
  await signInPersona(page, "admin");
  const pages: { url: string; next: boolean }[] = [];
  page.on("response", async (response) => {
    if (!/\/api\/2\.1\/unity-catalog\/catalogs\?/.test(response.url())) return;
    const body = (await response.json().catch(() => ({}))) as { next_page_token?: string };
    pages.push({ url: response.url(), next: Boolean(body.next_page_token) });
  });
  await page.goto(at("/sql"));
  const tree = await openTree(page, isMobile(testInfo));
  const system = tree.getByRole("treeitem", { name: "system", exact: true });
  await expect(system).toBeVisible({ timeout: 60_000 });
  await expect.poll(() => pages.length).toBeGreaterThan(0);
  for (const { url } of pages) expect(new URL(url).searchParams.get("max_results")).toBe("50");
  const more = tree.getByRole("button", { name: "Load more catalogs" });
  await expect(more).toHaveCount(pages.at(-1)!.next ? 1 : 0);
  // System is the last section, after the lake and database catalogs.
  const sections = await tree.getByRole("button", { name: /^(Lakehouse|Databases|Foreign|System) \d+$/ }).allInnerTexts();
  // Section labels are upper-cased by CSS (innerText).
  expect(sections.at(-1)).toMatch(/^system/i);
  await qaShot(page, testInfo, "sql-ui-tree-paging", tree);
});

test("the Catalog explorer uses the same tree", async ({ page }, testInfo) => {
  qa(testInfo, "catalog-tree", "Catalog explorer: the same tree with the selected table in accent and its path open");
  await page.goto(at("/catalog/demo/sales/orders"));
  await expect(page.getByRole("heading", { name: "orders", level: 1 })).toBeVisible({ timeout: 60_000 });
  const tree = await openTree(page, isMobile(testInfo));
  const orders = tree.getByRole("treeitem", { name: "orders", exact: true }).last();
  await expect(orders).toHaveAttribute("aria-selected", "true", { timeout: 60_000 });
  await qaShot(page, testInfo, "catalog-tree", tree);
});

test("marts have their own area next to Databases", async ({ page }, testInfo) => {
  qa(testInfo, "marts-area", "Marts area: list (or empty state), Create mart; no marts pane in the SQL editor");
  await page.goto(at("/marts"));
  await expect(page.getByRole("heading", { name: "Marts", level: 1 })).toBeVisible({ timeout: 30_000 });
  await expect(page.getByRole("button", { name: "Create mart" })).toBeVisible();
  // Loaded: a mart row, or the empty state (not the skeleton rows).
  const table = page.getByRole("table", { name: "Marts" });
  await expect(page.getByText("No marts").or(table.getByRole("button", { name: /^Query .* in SQL editor$/ })).first()).toBeVisible({ timeout: 30_000 });
  await qaShot(page, testInfo, "marts-area", [page.getByRole("heading", { name: "Marts", level: 1 }), table]);
});

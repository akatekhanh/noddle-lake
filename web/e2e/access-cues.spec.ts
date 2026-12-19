import { expect, test, type Page } from "@playwright/test";
import { isMobile } from "./helpers";
import { qa, qaShot } from "./qa";
import { at, signInPersona, useWorkspaceHost } from "./workspace-host";

// Permission cues of the catalog explorer (architecture.yaml#web_app.access_cues)
// against the dev personas on demo.sales.orders in workspace analytics:
// viewer browses it (BROWSE only), analyst reads it (SELECT), data-engineer
// reads and writes it (SELECT, MODIFY), ws-admin has no data access at all.
// Read-only: nothing is created.

test.setTimeout(120_000);

const TABLE = "/catalog/demo/sales/orders";

test.beforeEach(async ({ request, baseURL }) => {
  await useWorkspaceHost(request, baseURL);
});

async function openTable(page: Page) {
  await page.goto(at(TABLE));
  await expect(page.getByRole("heading", { name: "orders", level: 1 })).toBeVisible({ timeout: 60_000 });
}

/** The "Your access" fact of the page header. */
function yourAccess(page: Page) {
  return page.getByRole("term").filter({ hasText: /^Your access$/ }).first().locator("xpath=following-sibling::*[1]");
}

test("viewer: browse-only table with a lock, data actions disabled with the reason", async ({ page }, testInfo) => {
  qa(testInfo, "cues-viewer", "Viewer on demo.sales.orders: Your access Browse only; Query, Draft descriptions and Create metric view disabled naming SELECT");
  await signInPersona(page, "viewer");
  await openTable(page);
  await expect(yourAccess(page)).toHaveText(/Browse only/);
  const query = page.getByRole("button", { name: "Query", exact: true });
  await expect(query).toBeDisabled();
  await expect(page.getByText("Needs SELECT on table demo.sales.orders", { exact: false }).first()).toBeAttached();
  await expect(page.getByRole("button", { name: "Draft descriptions" })).toBeDisabled();
  await expect(page.getByRole("button", { name: "Create metric view" })).toBeDisabled();
  await qaShot(page, testInfo, "cues-viewer", [page.getByRole("heading", { name: "orders", level: 1 }), query]);

  // The schema's table list shows the row muted with the lock and its reason.
  await page.goto(at("/catalog/demo/sales"));
  const row = page.getByRole("table", { name: "Tables in demo.sales" }).getByRole("row", { name: /^orders/ });
  await expect(row.getByRole("img", { name: /^Browse only/ })).toBeVisible({ timeout: 60_000 });
  await qaShot(page, testInfo, "cues-viewer-list", row);
});

test("analyst: SELECT only - Query enabled, writing actions disabled naming MODIFY / CREATE TABLE", async ({ page }, testInfo) => {
  qa(testInfo, "cues-analyst", "Analyst on demo.sales.orders: Your access SELECT; Query is a link; Draft descriptions needs MODIFY; Create metric view needs CREATE TABLE on the schema");
  await signInPersona(page, "analyst");
  await openTable(page);
  await expect(yourAccess(page)).toHaveText(/SELECT/);
  await expect(yourAccess(page)).not.toHaveText(/MODIFY/);
  await expect(page.getByRole("link", { name: "Query", exact: true })).toHaveAttribute("href", /\/sql\?table=demo\.sales\.orders$/);
  await expect(page.getByRole("button", { name: "Draft descriptions" })).toBeDisabled();
  await expect(page.getByText("Needs MODIFY on table demo.sales.orders", { exact: false }).first()).toBeAttached();
  await expect(page.getByRole("button", { name: "Create metric view" })).toBeDisabled();
  await expect(page.getByText("needs CREATE TABLE on schema demo.sales", { exact: false }).first()).toBeAttached();
  await qaShot(page, testInfo, "cues-analyst", page.getByRole("heading", { name: "orders", level: 1 }));
});

test("data-engineer: SELECT and MODIFY, every table action enabled; Quality needs MANAGE", async ({ page }, testInfo) => {
  qa(testInfo, "cues-data-engineer", "Data engineer on demo.sales.orders: Your access SELECT MODIFY; Query, Draft descriptions, Create metric view enabled; Quality tab's Create monitor needs MANAGE");
  await signInPersona(page, "data-engineer");
  await openTable(page);
  await expect(yourAccess(page)).toHaveText(/SELECT.*MODIFY/);
  await expect(page.getByRole("link", { name: "Query", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Draft descriptions" })).toBeEnabled();
  await expect(page.getByRole("button", { name: "Create metric view" })).toBeEnabled();
  await qaShot(page, testInfo, "cues-data-engineer", page.getByRole("heading", { name: "orders", level: 1 }));

  await page.getByRole("tab", { name: "Quality" }).click();
  const panel = page.getByRole("tabpanel", { name: "Quality" });
  await expect(panel.getByRole("button", { name: "Create monitor" })).toBeDisabled({ timeout: 30_000 });
  await expect(panel.getByText("Needs MANAGE on table demo.sales.orders", { exact: false })).toBeAttached();
  await qaShot(page, testInfo, "quality-tab", panel);
});

test("ws-admin: no catalogs at all, and the create actions say why", async ({ page }, testInfo) => {
  qa(testInfo, "cues-ws-admin", "Workspace admin (no data grants): the catalog list and tree are empty with a reason; Create catalog disabled naming CREATE CATALOG");
  await signInPersona(page, "ws-admin");
  await page.goto(at("/catalog"));
  await expect(page.getByRole("heading", { name: "Catalog", level: 1 })).toBeVisible({ timeout: 60_000 });
  await expect(page.getByText("No catalogs yet")).toBeVisible({ timeout: 60_000 });
  await expect(page.getByRole("button", { name: "Catalogs 0" })).toBeVisible();
  // The page header's action and the empty state's are gated alike.
  await expect(page.getByRole("button", { name: "Create catalog" }).first()).toBeDisabled();
  await expect(page.getByRole("button", { name: "Create catalog" }).last()).toBeDisabled();
  await expect(page.getByText("Needs CREATE CATALOG on the metastore", { exact: false }).first()).toBeAttached();
  if (!isMobile(testInfo)) {
    await expect(page.getByRole("tree", { name: "Catalog browser" })).toContainText("No catalogs you can browse");
  }
  await qaShot(page, testInfo, "cues-ws-admin", page.getByText("No catalogs yet"));
});

test("the catalog tree marks browse-only objects with the lock badge", async ({ page }, testInfo) => {
  qa(testInfo, "cues-tree", "Viewer's catalog tree: demo and its tables carry the lock badge; the data-engineer's do not");
  await signInPersona(page, "viewer");
  await openTable(page);
  if (isMobile(testInfo)) await page.getByRole("button", { name: "Browse catalog" }).click();
  const tree = page.getByRole("tree", { name: "Catalog browser" }).last();
  const orders = tree.getByRole("treeitem", { name: "orders", exact: true });
  await expect(orders).toBeVisible({ timeout: 60_000 });
  await expect(orders.locator("[data-object-lock]").first()).toBeAttached();
  await qaShot(page, testInfo, "cues-tree", tree);

  await signInPersona(page, "data-engineer");
  await openTable(page);
  if (isMobile(testInfo)) await page.getByRole("button", { name: "Browse catalog" }).click();
  const own = page.getByRole("tree", { name: "Catalog browser" }).last().getByRole("treeitem", { name: "orders", exact: true });
  await expect(own).toBeVisible({ timeout: 60_000 });
  await expect(own.locator("[data-object-lock]")).toHaveCount(0);
});

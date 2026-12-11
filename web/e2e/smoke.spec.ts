import { expect, test } from "@playwright/test";
import { adminPrincipal, createTable, isMobile, openNav, shot } from "./helpers";

// Smoke over the real dev stack: account console -> workspace -> catalog,
// schema, grant, row filter. Runs once per project (desktop, mobile).
test("account admin creates a workspace and governs a catalog in it", async ({ page, request }, testInfo) => {
  const admin = adminPrincipal();
  const suffix = `${testInfo.project.name}_${Date.now().toString(36)}`;
  const workspace = `ws_${suffix}`;
  const catalog = `c_${suffix}`;

  // Sign in: an account admin lands in the account console.
  await page.goto("/sign-in");
  await expect(page.getByRole("heading", { name: "Development sign-in" })).toBeVisible();
  await shot(page, testInfo, "01-sign-in");
  await page.getByLabel("Principal name").fill(admin);
  await page.getByRole("button", { name: "Sign in" }).click();
  await page.waitForURL("**/account/workspaces");
  await expect(page.getByRole("heading", { name: "Workspaces", level: 1 })).toBeVisible();

  // Create a workspace.
  await page.getByRole("button", { name: "Create workspace" }).click();
  await page.getByLabel("Name").fill(workspace);
  await page.getByRole("button", { name: "Create", exact: true }).click();
  // The shared dev database holds many workspaces; the list pages by name.
  await page.getByRole("searchbox", { name: "Filter workspaces" }).fill(workspace);
  await expect(page.getByRole("cell", { name: workspace })).toBeVisible();
  await shot(page, testInfo, "02-account-workspaces");

  // Switch into it.
  await openNav(page, testInfo);
  await page.getByRole("button", { name: "Console: Account" }).last().click();
  await page.getByRole("menuitem", { name: workspace }).click();
  await page.waitForURL(`**/w/${workspace}/catalog`);
  await expect(page.getByRole("heading", { name: "Catalog", level: 1 })).toBeVisible();

  // Create a catalog, then a schema in it.
  await page.getByRole("button", { name: "Create catalog" }).first().click();
  await page.getByLabel("Name").fill(catalog);
  await page.getByRole("button", { name: "Create", exact: true }).click();
  await page.waitForURL(`**/w/${workspace}/catalog/${catalog}`);
  await page.getByRole("button", { name: "Create schema" }).first().click();
  await page.getByLabel("Name").fill("sales");
  await page.getByRole("button", { name: "Create", exact: true }).click();
  await page.waitForURL(`**/catalog/${catalog}/sales`);

  // Both show in the tree.
  if (isMobile(testInfo)) await page.getByRole("button", { name: "Browse catalog" }).click();
  const tree = page.getByRole("tree", { name: "Catalog browser" }).last();
  await expect(tree.getByRole("treeitem", { name: catalog })).toBeVisible();
  await expect(tree.getByRole("treeitem", { name: "sales" })).toBeVisible();
  await shot(page, testInfo, "03-tree");
  if (isMobile(testInfo)) await page.keyboard.press("Escape");

  // Grant SELECT on the catalog to another dev user.
  await page.goto(`/w/${workspace}/catalog/${catalog}?tab=permissions`);
  await page.getByRole("button", { name: "Grant", exact: true }).click();
  const grant = page.getByRole("dialog", { name: "Grant privileges" });
  await grant.getByLabel("Principal").fill("bob");
  await grant.getByLabel("SELECT", { exact: true }).check();
  await grant.getByRole("button", { name: "Grant", exact: true }).click();
  const bob = page.getByRole("row", { name: /bob/ });
  await expect(bob.getByText("SELECT", { exact: true })).toBeVisible();
  await shot(page, testInfo, "04-grant");

  // Row filter on a table created through the Iceberg REST catalog.
  await createTable(request, admin, catalog, "sales", "orders");
  await page.goto(`/w/${workspace}/catalog/${catalog}/sales/orders`);
  await expect(page.getByRole("cell", { name: "region" })).toBeVisible();
  await shot(page, testInfo, "05-table-columns");
  await page.getByRole("tab", { name: "Policies" }).click();
  await page.getByRole("button", { name: "Add row filter" }).click();
  const editor = page.getByRole("dialog", { name: "Add row filter" });
  await editor.getByLabel("Filter expression").fill("region = 'eu'");
  await shot(page, testInfo, "06-row-filter-editor");
  await editor.getByRole("button", { name: "Save" }).click();
  await expect(page.getByTestId("row-filter-expression")).toHaveText("region = 'eu'");
  await shot(page, testInfo, "07-row-filter-set");
  await page.getByRole("button", { name: "Remove", exact: true }).click();
  await page.getByRole("button", { name: "Remove filter" }).click();
  await expect(page.getByText("No row filter")).toBeVisible();
  await shot(page, testInfo, "08-row-filter-removed");
});

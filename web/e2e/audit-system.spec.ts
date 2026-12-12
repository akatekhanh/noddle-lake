import { expect, test, type Locator, type Page } from "@playwright/test";
import { qaAdmin, METASTORE, openNav } from "./helpers";
import { qaToken } from "./tenant";
import { areaShot, lake, signIn } from "./admin-setup";
import { qa, qaShot } from "./qa";

// Phase-4 smoke over the real dev stack: the account audit log, a
// workspace's audit log in settings, the system tables page and the
// read-only system catalog in the explorer. The shared dev database holds
// many events and workspaces, so every assertion first filters down to
// objects this run created (a unique principal or workspace).

/** Clicks Refresh until `row` shows: the audit write lands just after each call returns. */
async function refreshUntilVisible(page: Page, row: Locator) {
  await expect(async () => {
    await page.getByRole("button", { name: "Refresh" }).click();
    await expect(row).toBeVisible({ timeout: 2_000 });
  }).toPass({ timeout: 30_000 });
}

async function filterBy(page: Page, label: "Principal" | "Action", value: string) {
  // The Action box suggests known actions (a datalist), which makes it a combobox.
  const box = page.getByRole(label === "Action" ? "combobox" : "searchbox", { name: label, exact: true });
  await box.fill(value);
  await box.press("Enter");
  await expect(page).toHaveURL(new RegExp(`${label.toLowerCase()}=${value}`));
}

test("account admin filters the audit log and reads an event's request parameters", async ({ page, request }, testInfo) => {
  qa(testInfo, "audit-account", "audit log filters by principal and outcome; event detail shows request parameters");
  const admin = qaAdmin();
  const caller = `aud_${testInfo.project.name}_${Date.now().toString(36)}`;
  // One allowed call and one refused governance change, both by a fresh principal.
  await lake(request, caller, null, "GET", "/1.0/lake/me");
  const refused = await request.fetch(`${METASTORE}/api/2.1/unity-catalog/permissions/catalog/no_such_${caller}`, {
    method: "PATCH",
    headers: { authorization: `Bearer ${qaToken(caller, null)}` },
    data: { changes: [{ principal: `reader_${caller}`, add: ["SELECT"] }] },
  });
  expect(refused.status()).toBeGreaterThanOrEqual(400);

  await signIn(page, admin);
  await openNav(page, testInfo);
  await page.getByRole("link", { name: "Audit log" }).last().click();
  await expect(page.getByRole("heading", { name: "Audit log", level: 1 })).toBeVisible();

  await filterBy(page, "Principal", caller);
  const events = page.getByRole("table", { name: "Audit events" });
  const denied = events.getByRole("row", { name: /updatePermissions/ });
  await refreshUntilVisible(page, denied);
  await expect(events.getByRole("row", { name: /getCurrentPrincipal/ })).toBeVisible();
  await expect(denied.getByText("Failure")).toBeVisible();
  await areaShot(page, testInfo, "audit", "01-account-filtered");

  // Outcome filter: only the refused call is left.
  await page.getByRole("combobox", { name: "Outcome" }).click();
  await page.getByRole("option", { name: "Failure" }).click();
  await expect(page).toHaveURL(/outcome=failure/);
  await expect(events.getByRole("row", { name: /getCurrentPrincipal/ })).toHaveCount(0);
  await expect(denied).toBeVisible();

  // The event in a slide-over, with its request body as JSON.
  await denied.click();
  const panel = page.getByRole("dialog", { name: "updatePermissions" });
  await expect(panel.getByText(caller).first()).toBeVisible();
  await expect(panel.getByLabel("Request parameters")).toContainText(`reader_${caller}`);
  await expect(panel.getByLabel("Request parameters")).toContainText("SELECT");
  await areaShot(page, testInfo, "audit", "02-event-detail");
  await qaShot(page, testInfo, "audit-account", panel.getByLabel("Request parameters"));
  await panel.getByRole("button", { name: "Close panel" }).click();
  await expect(page).not.toHaveURL(/event=/);
});

test("a workspace admin reads the workspace's audit log in settings", async ({ page, request }, testInfo) => {
  qa(testInfo, "audit-workspace", "workspace settings audit log filters by action");
  const admin = qaAdmin();
  const workspace = `wau_${testInfo.project.name}_${Date.now().toString(36)}`;
  await lake(request, admin, null, "POST", "/1.0/lake/workspaces", { name: workspace });
  await lake(request, admin, workspace, "GET", "/2.1/unity-catalog/catalogs");

  await signIn(page, admin);
  await page.goto(`/w/${workspace}/settings`);
  await expect(page.getByRole("heading", { name: "Settings", level: 1 })).toBeVisible();
  await page.getByRole("tab", { name: "Audit log" }).click();
  await expect(page).toHaveURL(/tab=audit/);
  await expect(page.getByRole("combobox", { name: "Workspace" })).toHaveCount(0);
  await filterBy(page, "Action", "listCatalogs");
  const row = page.getByRole("table", { name: "Audit events" }).getByRole("row", { name: /listCatalogs/ }).first();
  await refreshUntilVisible(page, row);
  await expect(row.getByText("Success")).toBeVisible();
  await areaShot(page, testInfo, "audit", "03-workspace-settings");
  await qaShot(page, testInfo, "audit-workspace", row);
});

test("account admin sees the system tables and the read-only system catalog", async ({ page }, testInfo) => {
  qa(testInfo, "system-tables", "system tables listed with columns; system catalog opens read-only");
  const admin = qaAdmin();
  await signIn(page, admin);
  await openNav(page, testInfo);
  await page.getByRole("link", { name: "System tables" }).last().click();
  await expect(page.getByRole("heading", { name: "System tables", level: 1 })).toBeVisible();
  const tables = page.getByRole("table", { name: "System tables" });
  const audit = tables.getByRole("row", { name: /system\.access\.audit/ });
  await expect(audit).toBeVisible();
  await expect(tables.getByRole("row", { name: /system\.lakeflow\.job_runs/ })).toBeVisible();
  await expect(audit.getByRole("list", { name: "Columns of system.access.audit" }).getByRole("img", { name: "key" })).toHaveCount(1);
  await expect(page.getByText("How to read a system table")).toBeVisible();
  await areaShot(page, testInfo, "system", "01-system-tables");
  await qaShot(page, testInfo, "system-tables", audit);

  // The link opens the system catalog in a workspace's explorer, marked read-only.
  await page.getByRole("link", { name: /^Open the system catalog in / }).click();
  await page.waitForURL("**/catalog/system");
  await expect(page.getByRole("note")).toContainText("The system catalog is read-only.");
  await expect(page.getByRole("button", { name: "Create schema" })).toHaveCount(0);
  await areaShot(page, testInfo, "system", "02-system-catalog");
});

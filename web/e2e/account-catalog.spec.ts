import { expect, test } from "@playwright/test";
import { qaAdmin, openNav } from "./helpers";
import { areaShot, lake, signIn } from "./admin-setup";
import { qa, qaShot } from "./qa";

// Phase-5 smoke of Account console > Catalog over the real dev stack: the
// metastore list, its detail page (facts, assigned workspaces, the
// External data tab), the external access confirmation (cancelled, so
// the QA tenant's metastore is left as it was), and the metastore header of
// a workspace's catalog explorer linking back for account admins.

test("account admin opens the metastore from the account console and from the explorer", async ({ page, request }, testInfo) => {
  qa(testInfo, "account-catalog", "metastore list and detail (external data, admin change), explorer header links back");
  const admin = qaAdmin();
  const workspace = `mc_${testInfo.project.name}_${Date.now().toString(36)}`;
  await lake(request, admin, null, "POST", "/1.0/lake/workspaces", { name: workspace });

  await signIn(page, admin);
  await openNav(page, testInfo);
  await page.getByRole("link", { name: "Catalog" }).last().click();
  await expect(page.getByRole("heading", { name: "Catalog", level: 1 })).toBeVisible();
  const rows = page.getByRole("table", { name: "Metastores" }).getByRole("row");
  await expect(rows.nth(1)).toBeVisible();
  await areaShot(page, testInfo, "account", "catalog-01-metastores");
  await rows.nth(1).click();
  await expect(page).toHaveURL(/\/account\/catalog\/[0-9a-f-]{36}$/);
  const detailUrl = page.url();

  await expect(page.getByText("Storage root")).toBeVisible();
  await expect(page.getByRole("list", { name: "Assigned workspaces" }).getByText(workspace, { exact: true })).toBeVisible();
  await expect(page.getByRole("tab", { name: "External data" })).toBeVisible();

  const access = page.getByRole("button", { name: /^Turn (on|off)$/ });
  await access.click();
  const confirm = page.getByRole("dialog", { name: /external data access/ });
  await expect(confirm).toContainText("EXTERNAL USE SCHEMA");
  await areaShot(page, testInfo, "account", "catalog-02-external-access");
  await confirm.getByRole("button", { name: "Cancel" }).click();
  await expect(confirm).toBeHidden();

  await page.getByRole("button", { name: "Change admin" }).click();
  await expect(page.getByRole("dialog", { name: "Change metastore admin" })).toBeVisible();
  await page.getByRole("dialog", { name: "Change metastore admin" }).getByRole("button", { name: "Cancel" }).click();

  await page.goto(`/w/${workspace}/catalog`);
  const header = page.getByRole("region", { name: "Metastore" });
  await expect(header).toBeVisible();
  await areaShot(page, testInfo, "account", "catalog-03-explorer-header");
  await qaShot(page, testInfo, "account-catalog", header);
  await header.getByRole("link", { name: "Manage in account console" }).click();
  await expect(page).toHaveURL(detailUrl);
});

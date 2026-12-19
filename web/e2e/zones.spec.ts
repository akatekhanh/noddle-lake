import { expect, test } from "@playwright/test";
import { isMobile, qaAdmin, openNav, platformAdminPrincipal } from "./helpers";
import { lake, signIn, signInPlatform } from "./admin-setup";
import { qa, qaShot } from "./qa";

// The three zones of the console over the real dev stack: the platform
// console, the account console and a workspace console each show their own
// areas, and the console switcher moves between account and workspace.

test("platform console shows only the platform areas", async ({ page }, testInfo) => {
  qa(testInfo, "zones-platform", "platform admin lands on Accounts; the nav lists platform areas only");
  await signInPlatform(page, platformAdminPrincipal());
  await expect(page.getByRole("heading", { name: "Accounts", level: 1 })).toBeVisible();
  await openNav(page, testInfo);
  const nav = page.getByRole("navigation", { name: "Areas" }).last();
  await expect(nav.getByRole("link", { name: "Accounts" })).toBeVisible();
  await expect(nav.getByRole("link", { name: "Workspaces" })).toHaveCount(0);
  await expect(nav.getByRole("link", { name: "Catalog" })).toHaveCount(0);
  await qaShot(page, testInfo, "zones-platform", nav);
});

test("account console shows the account areas", async ({ page }, testInfo) => {
  qa(testInfo, "zones-account", "account admin lands in the account console with its areas");
  await signIn(page, qaAdmin());
  await expect(page).toHaveURL(/\/account(\/|$)/);
  await openNav(page, testInfo);
  const nav = page.getByRole("navigation", { name: "Areas" }).last();
  for (const area of ["Workspaces", "Identity", "Catalog", "Data planes", "Audit log", "System tables"]) {
    await expect(nav.getByRole("link", { name: area })).toBeVisible();
  }
  await expect(nav.getByRole("link", { name: "Jobs" })).toHaveCount(0);
  await qaShot(page, testInfo, "zones-account", nav);
});

test("the console switcher moves from the account into a workspace and back", async ({ page, request }, testInfo) => {
  qa(testInfo, "zones-workspace", "switcher opens a workspace console with workspace areas, and returns to the account");
  const admin = qaAdmin();
  const workspace = `zw_${testInfo.project.name}_${Date.now().toString(36)}`;
  await lake(request, admin, null, "POST", "/1.0/lake/workspaces", { name: workspace });
  await signIn(page, admin);
  // The console switcher sits in the top bar on every screen size (not in the phone's nav drawer).
  await page.getByRole("button", { name: "Console: Account" }).last().click();
  await page.getByRole("menuitem", { name: workspace }).click();
  await page.waitForURL(`**/w/${workspace}/**`);
  await expect(page.getByRole("heading", { name: "Catalog", level: 1 })).toBeVisible();
  await openNav(page, testInfo);
  const nav = page.getByRole("navigation", { name: "Areas" }).last();
  for (const area of ["Catalog", "SQL", "Jobs", "Settings"]) {
    await expect(nav.getByRole("link", { name: area })).toBeVisible();
  }
  await expect(nav.getByRole("link", { name: "Identity" })).toHaveCount(0);
  await qaShot(page, testInfo, "zones-workspace", nav);

  // Close the phone's nav drawer: the switcher is in the top bar behind it.
  if (isMobile(testInfo)) await page.keyboard.press("Escape");
  const switcher = page.getByRole("button", { name: `Workspace: ${workspace}` }).last();
  await expect(switcher).toBeVisible();
  await switcher.click();
  await page.getByRole("menuitem", { name: "Account console" }).click();
  await page.waitForURL("**/account/**");
  await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
});

import { expect, test } from "@playwright/test";
import { platformAdminPrincipal } from "./helpers";
import { areaShot, platformApi, signInPlatform, signInToAccount } from "./admin-setup";
import { hostOrigin } from "./console-hosts";
import { qa, qaShot } from "./qa";

// Phase-5 smoke of the platform console over the real dev stack (AC-TEN-02,
// AC-TEN-03 from the console's side): its own sign-in and session kind,
// create / filter / open accounts, quotas, suspend and reactivate, and the
// byoc deployment token shown once. The shared dev database holds accounts
// from earlier runs, so every assertion first filters down to this run's.

const suffix = (project: string) => `${project}-${Date.now().toString(36)}`;

test("platform admin creates, edits, suspends and reactivates an account", async ({ page }, testInfo) => {
  qa(testInfo, "platform-accounts", "create, filter, edit quotas, suspend and reactivate an account");
  const admin = platformAdminPrincipal();
  const name = `pc-${suffix(testInfo.project.name)}`;
  await signInPlatform(page, admin);
  await expect(page.getByRole("heading", { name: "Accounts", level: 1 })).toBeVisible();

  await page.getByRole("button", { name: "Create account" }).click();
  const dialog = page.getByRole("dialog", { name: "Create account" });
  await dialog.getByLabel("Name", { exact: true }).fill(name);
  await dialog.getByLabel("Display name").fill("Playwright tenant");
  await dialog.getByLabel("Region").fill("local");
  await dialog.getByLabel("First account admin").fill(`admin-${name}`);
  await expect(dialog.getByLabel("Max workspaces")).toHaveValue("10");
  await expect(dialog.getByLabel("Workspace creations per day")).toHaveValue("5");
  await areaShot(page, testInfo, "platform", "01-create");
  await dialog.getByRole("button", { name: "Create", exact: true }).click();
  await expect(dialog).toBeHidden();

  await page.getByRole("searchbox", { name: "Filter accounts" }).fill(name);
  const row = page.getByRole("table", { name: "Accounts" }).getByRole("row", { name: new RegExp(name) });
  await expect(row).toBeVisible();
  await expect(row.getByText("Active")).toBeVisible();
  await areaShot(page, testInfo, "platform", "02-list");

  await row.click();
  const panel = page.getByRole("dialog", { name });
  await expect(panel.getByRole("meter", { name: "Workspaces" })).toBeVisible();
  await panel.getByLabel("Max workspaces").fill("12");
  await panel.getByRole("button", { name: "Save changes" }).click();
  await expect(page.getByText(`Account ${name} updated.`, { exact: true })).toBeVisible();
  await expect(panel.getByRole("meter", { name: "Workspaces" })).toHaveAttribute("aria-valuemax", "12");

  await panel.getByRole("button", { name: "Suspend", exact: true }).click();
  const confirm = page.getByRole("dialog", { name: "Suspend account" });
  await confirm.getByRole("button", { name: "Suspend", exact: true }).click();
  await expect(panel.getByRole("button", { name: "Reactivate" })).toBeVisible();
  await areaShot(page, testInfo, "platform", "03-suspended");
  await qaShot(page, testInfo, "platform-accounts", panel);
  await panel.getByRole("button", { name: "Close panel" }).click();

  // Status filter is server side: the suspended account shows under Suspended only.
  await page.getByRole("combobox", { name: "Status" }).click();
  await page.getByRole("option", { name: "Suspended" }).click();
  await expect(page).toHaveURL(/status=suspended/);
  await expect(row).toBeVisible();
  await page.getByRole("combobox", { name: "Status" }).click();
  await page.getByRole("option", { name: "Active" }).click();
  await expect(row).toHaveCount(0);

  await page.getByRole("combobox", { name: "Status" }).click();
  await page.getByRole("option", { name: "Any status" }).click();
  await row.click();
  await panel.getByRole("button", { name: "Reactivate" }).click();
  await page.getByRole("dialog", { name: "Reactivate account" }).getByRole("button", { name: "Reactivate" }).click();
  await expect(panel.getByRole("button", { name: "Suspend", exact: true })).toBeVisible();
});

test("a byoc account's deployment token is shown once", async ({ page }, testInfo) => {
  qa(testInfo, "platform-byoc-token", "byoc account deployment token shown once, never again in the panel");
  const name = `pb-${suffix(testInfo.project.name)}`;
  await signInPlatform(page, platformAdminPrincipal());
  await page.getByRole("button", { name: "Create account" }).click();
  const dialog = page.getByRole("dialog", { name: "Create account" });
  await dialog.getByLabel("Name", { exact: true }).fill(name);
  await dialog.getByLabel("First account admin").fill(`admin-${name}`);
  await dialog.getByRole("combobox", { name: "Deployment mode" }).click();
  await page.getByRole("option", { name: "BYOC" }).click();
  await dialog.getByRole("button", { name: "Create", exact: true }).click();

  const created = page.getByRole("dialog", { name: "Account created" });
  await expect(created.getByText("Shown once")).toBeVisible();
  await expect(created.getByRole("textbox", { name: "Deployment token" })).not.toHaveValue("");
  await areaShot(page, testInfo, "platform", "04-byoc-token");
  await qaShot(page, testInfo, "platform-byoc-token", created);
  await created.getByRole("button", { name: "Done" }).click();

  await page.getByRole("searchbox", { name: "Filter accounts" }).fill(name);
  await page.getByRole("table", { name: "Accounts" }).getByRole("row", { name: new RegExp(name) }).click();
  const panel = page.getByRole("dialog", { name });
  await expect(panel.getByRole("heading", { name: "BYOC deployment" })).toBeVisible();
  await expect(panel.getByText("Deployment token")).toHaveCount(0);
});

test("platform and account sessions never open each other's console", async ({ page, request }, testInfo) => {
  qa(testInfo, "platform-session-isolation", "platform and account sessions are redirected to their own sign-in");
  const admin = platformAdminPrincipal();
  const name = `ps-${suffix(testInfo.project.name)}`;
  const first = `admin-${name}`;
  await platformApi(request, admin, "POST", "/1.0/platform/accounts", { name, first_admin: first });

  // With one host per console the consoles are on other hosts (hostOrigin); on one host, the same origin.
  await signInPlatform(page, admin);
  await page.goto(`${await hostOrigin(page, `${name}.admin`)}/account/workspaces`);
  await expect(page).toHaveURL(/\/sign-in\?next=/);

  await page.context().clearCookies();
  await signInToAccount(page, name, first);
  await page.goto(`${await hostOrigin(page, "platform")}/platform/accounts`);
  await expect(page).toHaveURL(/\/platform\/sign-in\?next=/);
  await qaShot(page, testInfo, "platform-session-isolation", page.getByRole("main").or(page.locator("form")).first());
});

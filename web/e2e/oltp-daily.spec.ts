import { expect, test, type APIRequestContext, type Page, type TestInfo } from "@playwright/test";
import { signIn } from "./admin-setup";
import { qaAdmin } from "./helpers";
import { qa, qaShot } from "./qa";
import { availableInstance, card, createWorkspace, getJson, uniqueSuffix } from "./qa-workloads";

// OLTP daily operations over the real dev stack: stop and start a database
// instance from its slide-over, and take a backup that lands in the list.

test.setTimeout(240_000);

async function openInstance(request: APIRequestContext, testInfo: TestInfo, page: Page) {
  const admin = qaAdmin();
  const suffix = uniqueSuffix(testInfo);
  const workspace = `wd_${suffix}`;
  const instance = `db_${suffix}`.toLowerCase();
  await createWorkspace(request, admin, workspace);
  await availableInstance(request, admin, workspace, instance);
  await signIn(page, admin);
  await page.goto(`/w/${workspace}/oltp?drawer=${instance}`);
  const panel = page.getByRole("dialog", { name: instance });
  await expect(panel.getByText("Available", { exact: true })).toBeVisible();
  return { admin, workspace, instance, panel };
}

test("an instance is stopped and started again from its slide-over", async ({ page, request }, testInfo) => {
  qa(testInfo, "oltp-stop-start", "Stop takes an available instance to Stopped (Connect disabled); Start brings it back to Available");
  const { admin, workspace, instance, panel } = await openInstance(request, testInfo, page);

  await panel.getByRole("button", { name: "Stop", exact: true }).click();
  const confirm = page.getByRole("alertdialog", { name: "Stop instance" }).or(page.getByRole("dialog", { name: "Stop instance" }));
  await confirm.getByRole("button", { name: "Stop instance" }).click();
  await expect(panel.getByText("Stopped", { exact: true })).toBeVisible({ timeout: 30_000 });
  await expect(panel.getByRole("button", { name: "Connect" })).toBeDisabled();
  await expect(panel.getByRole("button", { name: "Start", exact: true })).toBeEnabled();
  expect((await getJson(request, admin, workspace, `/1.0/lake/database-instances/${instance}`)).state).toBe("STOPPED");
  await qaShot(page, testInfo, "oltp-stop-start", panel.locator("dl").first());

  await panel.getByRole("button", { name: "Start", exact: true }).click();
  const start = page.getByRole("dialog", { name: "Start instance" });
  await start.getByRole("button", { name: "Start", exact: true }).click();
  await expect(start).toBeHidden();
  await expect(panel.getByText("Available", { exact: true })).toBeVisible({ timeout: 30_000 });
  await expect(panel.getByRole("button", { name: "Connect" })).toBeEnabled();
  await expect(panel.getByRole("button", { name: "Stop", exact: true })).toBeEnabled();
});

test("Back up now takes a manual backup that is listed as succeeded", async ({ page, request }, testInfo) => {
  qa(testInfo, "oltp-backup", "Back up now adds a manual backup to the instance's Backups tab and it ends Succeeded with a size");
  const { instance, panel } = await openInstance(request, testInfo, page);

  await panel.getByRole("tab", { name: "Backups" }).click();
  const backups = card(panel, "Backups");
  const table = backups.getByRole("table", { name: `Backups of ${instance}` });
  await expect(backups.getByText("No backups yet")).toBeVisible();
  await backups.getByRole("button", { name: "Back up now" }).click();
  await expect(page.getByText(`Backup of ${instance} started.`, { exact: true })).toBeVisible();

  const row = table.getByRole("row").filter({ hasText: "manual" }).or(table.getByRole("row").filter({ hasText: "Succeeded" }));
  await expect(row.first()).toBeVisible({ timeout: 30_000 });
  await expect(table.getByText("Succeeded", { exact: true })).toBeVisible({ timeout: 60_000 });
  await qaShot(page, testInfo, "oltp-backup", backups);
});

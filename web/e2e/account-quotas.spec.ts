import { expect, test } from "@playwright/test";
import { openNav, platformAdminPrincipal } from "./helpers";
import { areaShot, platformApi, signInToAccount } from "./admin-setup";
import { qa, qaShot } from "./qa";

// Phase-5 smoke of quotas in the account console over the real dev stack
// (AC-TEN-02, AC-TEN-04): a platform admin provisions an account with
// max_workspaces 2 (its default workspace counts), its first admin signs in
// naming the account, creates one workspace, is refused the next one inline
// with RESOURCE_EXHAUSTED, and succeeds once the platform raises the quota.

test("account admin sees quotas, hits RESOURCE_EXHAUSTED, and succeeds after the quota is raised", async ({ page, request }, testInfo) => {
  qa(testInfo, "account-quotas", "workspace quota meter, RESOURCE_EXHAUSTED inline, success after the quota is raised");
  const platform = platformAdminPrincipal();
  const stamp = `${testInfo.project.name}-${Date.now().toString(36)}`;
  const name = `aq-${stamp}`;
  const admin = `admin-${stamp}`;
  const account = await platformApi(request, platform, "POST", "/1.0/platform/accounts", {
    name,
    first_admin: admin,
    quotas: { max_workspaces: 2, workspace_creations_per_day: 5 },
  });

  await signInToAccount(page, name, admin);
  await page.waitForURL("**/account/workspaces");
  const workspaces = page.getByRole("meter", { name: "Workspaces" });
  await expect(workspaces).toHaveAttribute("aria-valuetext", "1 of 2");
  await areaShot(page, testInfo, "quotas", "01-overview");

  const create = async (workspace: string) => {
    await page.getByRole("button", { name: "Create workspace" }).click();
    const dialog = page.getByRole("dialog", { name: "Create workspace" });
    await dialog.getByLabel("Name").fill(workspace);
    await dialog.getByRole("button", { name: "Create", exact: true }).click();
    return dialog;
  };

  const first = await create(`w1_${stamp.replaceAll("-", "_")}`);
  await expect(first).toBeHidden();
  await expect(workspaces).toHaveAttribute("aria-valuetext", "2 of 2");

  const second = await create(`w2_${stamp.replaceAll("-", "_")}`);
  await expect(second.getByText("Workspace quota reached")).toBeVisible();
  await areaShot(page, testInfo, "quotas", "02-refused");
  await qaShot(page, testInfo, "account-quotas", second);
  await second.getByRole("button", { name: "Cancel" }).click();
  await page.getByRole("searchbox", { name: "Filter by name or host label" }).fill("w2_");
  await expect(page.getByRole("table", { name: "Workspaces" }).getByRole("row", { name: /w2_/ })).toHaveCount(0);
  await page.getByRole("searchbox", { name: "Filter by name or host label" }).fill("");

  await platformApi(request, platform, "PATCH", `/1.0/platform/accounts/${account.id}`, { quotas: { max_workspaces: 3 } });
  await page.reload();
  await expect(workspaces).toHaveAttribute("aria-valuetext", "2 of 3");
  const third = await create(`w2_${stamp.replaceAll("-", "_")}`);
  await expect(third).toBeHidden();
  await openNav(page, testInfo);
  await areaShot(page, testInfo, "quotas", "03-raised");
});

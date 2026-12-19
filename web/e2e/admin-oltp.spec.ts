import { expect, test } from "@playwright/test";
import { qaAdmin, openNav } from "./helpers";
import { areaShot, lake, signIn, workspaceWithTable } from "./admin-setup";
import { qa, qaShot } from "./qa";

// Smoke over the real dev stack with a connected lake-agent: the account
// console (workspaces with counts, members, groups, data planes), then a
// workspace's databases (instance, synced table), settings and Explain
// access. Runs once per project (desktop, mobile).
test("account admin manages workspaces, groups and sees the data plane", async ({ page, request }, testInfo) => {
  qa(testInfo, "account-workspaces-groups", "workspace members, a new group with a member, connected agents");
  const admin = qaAdmin();
  const suffix = `${testInfo.project.name}_${Date.now().toString(36)}`;
  const workspace = `wa_${suffix}`;
  const group = `g_${suffix}`;
  await lake(request, admin, null, "POST", "/1.0/lake/workspaces", { name: workspace });

  await signIn(page, admin);
  await page.waitForURL("**/account/workspaces");
  await page.getByRole("searchbox", { name: "Filter by name or host label" }).fill(workspace);
  const row = page.getByRole("row", { name: new RegExp(workspace) });
  await expect(row).toBeVisible();
  await areaShot(page, testInfo, "account", "01-workspaces");

  // Workspace detail: add a member.
  await row.click();
  const panel = page.getByRole("dialog", { name: workspace });
  await expect(panel.getByRole("row", { name: new RegExp(admin) })).toBeVisible();
  await panel.getByLabel("User or group").fill(`bob_${suffix}`);
  await panel.getByRole("button", { name: "Add", exact: true }).click();
  await expect(panel.getByRole("row", { name: new RegExp(`bob_${suffix}`) })).toBeVisible();
  await areaShot(page, testInfo, "account", "02-workspace-members");
  await panel.getByRole("button", { name: "Close panel" }).click();
  await expect(row.getByRole("cell", { name: "2", exact: true })).toBeVisible();

  // Identity: create a group and add a user.
  await openNav(page, testInfo);
  await page.getByRole("link", { name: "Identity" }).last().click();
  await expect(page.getByRole("heading", { name: "Identity", level: 1 })).toBeVisible();
  await page.getByRole("tab", { name: "Groups" }).click();
  await page.getByRole("button", { name: "Create group" }).click();
  await page.getByRole("textbox", { name: "Name", exact: true }).fill(group);
  await page.getByRole("button", { name: "Create", exact: true }).click();
  const groupPanel = page.getByRole("dialog", { name: group });
  await groupPanel.getByLabel("User").fill(`bob_${suffix}`);
  await groupPanel.getByRole("button", { name: "Add", exact: true }).click();
  await expect(groupPanel.getByRole("row", { name: new RegExp(`bob_${suffix}`) })).toBeVisible();
  await areaShot(page, testInfo, "account", "03-group");
  await groupPanel.getByRole("button", { name: "Close panel" }).click();
  await page.getByRole("searchbox", { name: "Filter groups" }).fill(group);
  await expect(page.getByRole("row", { name: new RegExp(group) })).toBeVisible();

  // Data planes: at least one connected agent.
  await openNav(page, testInfo);
  await page.getByRole("link", { name: "Data planes" }).last().click();
  await expect(page.getByRole("heading", { name: "Data planes", level: 1 })).toBeVisible();
  await expect(page.getByRole("table", { name: "Connected agents" }).getByRole("row").nth(1)).toBeVisible();
  await areaShot(page, testInfo, "account", "04-data-planes");
  await qaShot(page, testInfo, "account-workspaces-groups", page.getByRole("table", { name: "Connected agents" }));
});

test("a workspace syncs a lake table into a database instance and explains access", async ({ page, request }, testInfo) => {
  qa(testInfo, "oltp-synced-table", "database instance provisions, a lake table syncs into it, explain access");
  test.setTimeout(300_000);
  const admin = qaAdmin();
  const suffix = `${testInfo.project.name}_${Date.now().toString(36)}`;
  const workspace = `wo_${suffix}`;
  const catalog = `c_${suffix}`;
  const instance = `db_${suffix}`.toLowerCase();
  await workspaceWithTable(request, admin, workspace, catalog);
  await signIn(page, admin);

  // Databases: create an instance and wait for its provisioning job.
  await page.goto(`/w/${workspace}/oltp`);
  await expect(page.getByRole("heading", { name: "Databases", level: 1 })).toBeVisible();
  await page.getByRole("button", { name: "Create instance" }).first().click();
  await page.getByRole("textbox", { name: "Name", exact: true }).fill(instance);
  await page.getByRole("button", { name: "Create", exact: true }).click();
  const panel = page.getByRole("dialog", { name: instance });
  await expect(panel.getByText(/Queued|Provisioning/).first()).toBeVisible();
  await areaShot(page, testInfo, "oltp", "01-provisioning");
  await expect(panel.getByText("Available")).toBeVisible({ timeout: 120_000 });
  await areaShot(page, testInfo, "oltp", "02-available");

  // Synced table from the lake table.
  await panel.getByRole("button", { name: "Create synced table" }).click();
  const dialog = page.getByRole("dialog", { name: "Create synced table" });
  await dialog.getByRole("combobox", { name: "Source catalog" }).click();
  await page.getByRole("option", { name: catalog }).click();
  await dialog.getByRole("combobox", { name: "Source schema" }).click();
  await page.getByRole("option", { name: "sales" }).click();
  await dialog.getByRole("combobox", { name: "Source table" }).click();
  await page.getByRole("option", { name: "orders" }).click();
  await areaShot(page, testInfo, "oltp", "03-create-synced-table");
  await dialog.getByRole("button", { name: "Create", exact: true }).click();
  const synced = panel.getByRole("row", { name: /orders/ });
  await expect(synced.getByText("Synced", { exact: true })).toBeVisible({ timeout: 120_000 });
  await expect(synced.getByText(/Holds snapshot/)).toBeVisible();
  await areaShot(page, testInfo, "oltp", "04-synced");
  await qaShot(page, testInfo, "oltp-synced-table", synced);
  await panel.getByRole("tab", { name: "Permissions" }).click();
  await expect(panel.getByText("IS_OWNER").first()).toBeVisible();
  await areaShot(page, testInfo, "oltp", "05-permissions");

  // Settings: this workspace's members, editable for its admin.
  await page.goto(`/w/${workspace}/settings`);
  await expect(page.getByRole("heading", { name: "Settings", level: 1 })).toBeVisible();
  await expect(page.getByRole("row", { name: new RegExp(admin) })).toBeVisible();
  await areaShot(page, testInfo, "settings", "01-members");

  // Explain access on the table.
  await page.goto(`/w/${workspace}/catalog/${catalog}/sales/orders?tab=permissions`);
  await page.getByRole("button", { name: "Explain access" }).click();
  const explain = page.getByRole("dialog", { name: "Explain access" });
  const privileges = explain.getByRole("list", { name: "Effective privileges" });
  await expect(privileges.getByText("SELECT", { exact: true })).toBeVisible();
  await expect(privileges.getByText("ownership").first()).toBeVisible();
  await areaShot(page, testInfo, "access", "01-explain-self");
  await explain.getByLabel("Principal").fill(`nobody_${suffix}`);
  await explain.getByRole("button", { name: "Explain", exact: true }).click();
  await expect(explain.getByText("No effective privileges")).toBeVisible();
  await areaShot(page, testInfo, "access", "02-explain-other");
});

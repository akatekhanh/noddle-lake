import { expect, test } from "@playwright/test";
import { signIn } from "./admin-setup";
import { qaAdmin } from "./helpers";
import { qa, qaShot } from "./qa";
import { choose, createCompute, createWorkspace, pageHeader, startCompute, uniqueSuffix } from "./qa-workloads";

// Compute over the real dev stack: create a SQL warehouse from the console,
// start and stop it, share it through its ACL, and read its health. Every
// test makes its own workspace, so counts from parallel runs never leak in.

test("an admin creates a SQL warehouse from the compute page", async ({ page, request }, testInfo) => {
  qa(testInfo, "compute-create", "Create compute opens the new SQL warehouse's page, stopped, owned by its creator");
  const admin = qaAdmin();
  const suffix = uniqueSuffix(testInfo);
  const workspace = `wc_${suffix}`;
  const name = `wh_${suffix}`;
  await createWorkspace(request, admin, workspace);
  await signIn(page, admin);

  await page.goto(`/w/${workspace}/compute`);
  await expect(page.getByRole("heading", { name: "Compute", level: 1 })).toBeVisible();
  await page.getByRole("button", { name: "Create compute" }).first().click();
  const dialog = page.getByRole("dialog", { name: "Create compute" });
  await dialog.getByLabel("Name").fill(name);
  await expect(dialog.getByRole("radio", { name: "DuckDB" })).toHaveAttribute("aria-checked", "true");
  await choose(page, dialog, "Kind", "SQL warehouse");
  await dialog.getByRole("button", { name: "Create", exact: true }).click();

  await page.waitForURL(/\/compute\/[0-9a-f-]{36}$/);
  const header = pageHeader(page, name);
  await expect(header).toBeVisible();
  await expect(header.getByText("Stopped", { exact: true })).toBeVisible();
  await expect(header.getByText("SQL warehouse", { exact: true })).toBeVisible();
  // The header facts: Owner, then the owner chip (with "you" for the caller).
  await expect(header.getByRole("term").filter({ hasText: /^Owner$/ }).locator("xpath=following-sibling::*[1]")).toContainText(admin);
  await qaShot(page, testInfo, "compute-create", header);

  // It is listed under SQL warehouses.
  await page.goto(`/w/${workspace}/compute?kind=sql_warehouse`);
  await expect(page.getByRole("table", { name: "Computes" }).getByRole("link", { name })).toBeVisible();
});

test("a managed compute starts and stops from its page", async ({ page, request }, testInfo) => {
  qa(testInfo, "compute-start-stop", "Start moves a stopped compute to Running; Stop brings it back to Stopped");
  const admin = qaAdmin();
  const suffix = uniqueSuffix(testInfo);
  const workspace = `wc_${suffix}`;
  await createWorkspace(request, admin, workspace);
  const compute = await createCompute(request, admin, workspace, `pool_${suffix}`, "job_pool");
  await signIn(page, admin);

  await page.goto(`/w/${workspace}/compute/${compute.id}`);
  const header = pageHeader(page, compute.name);
  await expect(header.getByText("Stopped", { exact: true })).toBeVisible();
  await header.getByRole("button", { name: `Start ${compute.name}` }).click();
  await expect(header.getByText("Running", { exact: true })).toBeVisible({ timeout: 60_000 });
  await expect(header.getByRole("button", { name: `Stop ${compute.name}` })).toBeVisible();
  await qaShot(page, testInfo, "compute-start-stop", header);

  await header.getByRole("button", { name: `Stop ${compute.name}` }).click();
  await expect(header.getByText("Stopped", { exact: true })).toBeVisible({ timeout: 60_000 });
  await expect(header.getByRole("button", { name: `Start ${compute.name}` })).toBeVisible();

  // The list agrees.
  await page.goto(`/w/${workspace}/compute`);
  const row = page.getByRole("row").filter({ has: page.getByRole("link", { name: compute.name }) });
  await expect(row.getByText("Stopped", { exact: true })).toBeVisible();
});

test("the owner grants CAN_USE on a compute and sees it in the ACL", async ({ page, request }, testInfo) => {
  qa(testInfo, "compute-permissions", "Granting CAN_USE adds the principal to the compute ACL next to the owner's IS_OWNER");
  const admin = qaAdmin();
  const suffix = uniqueSuffix(testInfo);
  const workspace = `wc_${suffix}`;
  const grantee = `bob_${suffix}`;
  await createWorkspace(request, admin, workspace);
  const compute = await createCompute(request, admin, workspace, `wh_${suffix}`, "sql_warehouse");
  await signIn(page, admin);

  await page.goto(`/w/${workspace}/compute/${compute.id}`);
  await page.getByRole("tab", { name: "Permissions" }).click();
  const acl = page.getByRole("table", { name: `Permissions on compute ${compute.name}` });
  await expect(acl.getByRole("row", { name: new RegExp(admin) }).getByText("IS_OWNER")).toBeVisible();
  await page.getByRole("button", { name: "Grant", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Grant access" });
  await dialog.getByLabel("Principal").fill(grantee);
  await choose(page, dialog, "Level", "CAN_USE");
  await dialog.getByRole("button", { name: "Grant", exact: true }).click();
  await expect(dialog).toBeHidden();

  const row = acl.getByRole("row", { name: new RegExp(grantee) });
  await expect(row.getByText("CAN_USE", { exact: true })).toBeVisible();
  await qaShot(page, testInfo, "compute-permissions", acl);

  // The grant is stored: it is still there after a reload.
  await page.reload();
  await expect(acl.getByRole("row", { name: new RegExp(grantee) }).getByText("CAN_USE", { exact: true })).toBeVisible();
});

test("a running compute shows its health on the detail page", async ({ page, request }, testInfo) => {
  qa(testInfo, "compute-health", "The Health tab shows state Running, its state timeline and the connected agent heartbeat");
  const admin = qaAdmin();
  const suffix = uniqueSuffix(testInfo);
  const workspace = `wc_${suffix}`;
  await createWorkspace(request, admin, workspace);
  const compute = await createCompute(request, admin, workspace, `wh_${suffix}`, "sql_warehouse");
  await startCompute(request, admin, workspace, compute.id);
  await signIn(page, admin);

  await page.goto(`/w/${workspace}/compute/${compute.id}?tab=health`);
  const panel = page.getByRole("tabpanel", { name: "Health" });
  await expect(panel).toBeVisible();
  await expect(panel.getByText("Running", { exact: true }).first()).toBeVisible({ timeout: 30_000 });
  await expect(panel.getByRole("region", { name: "State over time" })).toBeVisible();
  await expect(panel.getByRole("region", { name: "Agent heartbeats" }).getByText("Connected", { exact: true }).first()).toBeVisible();
  await qaShot(page, testInfo, "compute-health", panel);
});

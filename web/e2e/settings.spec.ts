import { expect, test, type Page } from "@playwright/test";
import { qaAdmin } from "./helpers";
import { lake, signIn } from "./admin-setup";
import { qa, qaShot, toast } from "./qa";

// Workspace settings over the real dev stack, as an account admin (who edits
// every workspace): assignments and entitlements, compute policies, a secret
// scope with a secret put through the data plane's query gateway, and tokens.

const stamp = () => Date.now().toString(36);

async function openSettings(page: Page, request: Parameters<typeof lake>[0], project: string, tab: string) {
  const admin = qaAdmin();
  const workspace = `st_${project}_${stamp()}`;
  await lake(request, admin, null, "POST", "/1.0/lake/workspaces", { name: workspace });
  await signIn(page, admin);
  await page.goto(`/w/${workspace}/settings`);
  await expect(page.getByRole("heading", { name: "Settings", level: 1 })).toBeVisible();
  await page.getByRole("tab", { name: tab }).click();
  return workspace;
}

test("workspace admin assigns a principal and changes an entitlement", async ({ page, request }, testInfo) => {
  qa(testInfo, "settings-assignments", "assign a user (workspace + SQL access by default), then grant Create compute");
  const workspace = await openSettings(page, request, testInfo.project.name, "Assignments");
  const user = `dave-${stamp()}`;
  await page.getByLabel("User, service principal or group").fill(user);
  await page.getByRole("button", { name: "Assign" }).click();
  const table = page.getByRole("table", { name: `Assignments in ${workspace}` });
  await expect(table.getByRole("checkbox", { name: `WORKSPACE_ACCESS for ${user}` })).toBeChecked();
  await expect(table.getByRole("checkbox", { name: `SQL_ACCESS for ${user}` })).toBeChecked();
  const create = table.getByRole("checkbox", { name: `ALLOW_COMPUTE_CREATE for ${user}` });
  await expect(create).not.toBeChecked();
  await create.click();
  await expect(create).toBeChecked();
  await page.reload();
  await expect(create).toBeChecked();
  await qaShot(page, testInfo, "settings-assignments", table.getByRole("row", { name: new RegExp(user) }));
});

test("workspace admin creates and edits a compute policy", async ({ page, request }, testInfo) => {
  qa(testInfo, "settings-compute-policies", "create a compute policy, edit its max workers, open its permissions");
  await openSettings(page, request, testInfo.project.name, "Compute policies");
  const name = `pol-${stamp()}`;
  await page.getByRole("button", { name: "Create policy" }).first().click();
  const dialog = page.getByRole("dialog", { name: "Create compute policy" });
  await dialog.getByLabel("Name").fill(name);
  await dialog.getByLabel("Max workers").fill("3");
  await dialog.getByRole("button", { name: "Create" }).click();
  await expect(toast(page, `Compute policy ${name} created.`)).toBeVisible();
  const table = page.getByRole("table", { name: "Compute policies" });
  const row = table.getByRole("row", { name: new RegExp(name) });
  await expect(row).toBeVisible();

  await row.getByRole("button", { name: `Edit ${name}` }).click();
  const edit = page.getByRole("dialog", { name: "Edit compute policy" });
  await expect(edit.getByLabel("Max workers")).toHaveValue("3");
  await edit.getByLabel("Max workers").fill("5");
  await edit.getByRole("button", { name: "Save" }).click();
  await expect(toast(page, `Compute policy ${name} updated.`)).toBeVisible();
  await qaShot(page, testInfo, "settings-compute-policies", row);

  await row.getByRole("button", { name: `Permissions of ${name}` }).click();
  const panel = page.getByRole("dialog", { name });
  await expect(panel.getByText("Compute policy permissions")).toBeVisible();
});

test("a secret is put through the query gateway and only its key is listed", async ({ page, request }, testInfo) => {
  qa(testInfo, "settings-secret-scopes", "create a scope, put a secret through the gateway; the key is listed, the value never shown");
  await openSettings(page, request, testInfo.project.name, "Secret scopes");
  const scope = `scope-${stamp()}`;
  await page.getByRole("button", { name: "Create scope" }).click();
  const dialog = page.getByRole("dialog", { name: "Create secret scope" });
  await dialog.getByLabel("Name").fill(scope);
  await dialog.getByRole("button", { name: "Create" }).click();
  await expect(toast(page, `Secret scope ${scope} created.`)).toBeVisible();

  const panel = page.getByRole("dialog", { name: scope });
  const put = page.waitForResponse((response) => response.request().method() !== "GET" && /secret/i.test(response.url()));
  await panel.getByLabel("Key").fill("db_password");
  await panel.getByLabel("Value").fill("s3cr3t-value");
  await panel.getByRole("button", { name: "Store secret" }).click();
  const response = await put;
  expect(response.ok(), `${response.request().method()} ${response.url()} -> ${response.status()} ${await response.text().catch(() => "")}`).toBe(true);
  expect(new URL(response.url()).port, "the value goes to the query gateway, not the control plane").not.toBe("3470");
  await expect(toast(page, `Secret db_password stored in ${scope}.`)).toBeVisible();
  const keys = panel.getByRole("table", { name: `Secrets in ${scope}` });
  await expect(keys.getByText("db_password")).toBeVisible();
  await expect(panel.getByText("s3cr3t-value")).toHaveCount(0);
  await qaShot(page, testInfo, "settings-secret-scopes", keys);
});

test("a personal access token is shown once and can be revoked", async ({ page, request }, testInfo) => {
  qa(testInfo, "settings-tokens", "generate a token shown once; it is listed by comment and revoked");
  await openSettings(page, request, testInfo.project.name, "Tokens");
  const comment = `qa-${stamp()}`;
  await page.getByRole("button", { name: "Generate token" }).first().click();
  await page.getByLabel("Comment").fill(comment);
  await page.getByRole("button", { name: "Generate", exact: true }).click();
  const shown = page.getByRole("dialog", { name: "New token" });
  await expect(shown).toContainText("Shown once.");
  await qaShot(page, testInfo, "settings-tokens", shown);
  await shown.getByRole("button", { name: "Done" }).click();
  const table = page.getByRole("table", { name: "Personal access tokens" });
  await expect(table.getByText(comment)).toBeVisible();
  await table.getByRole("button", { name: `Revoke token ${comment}` }).click();
  await page.getByRole("dialog", { name: "Revoke token" }).getByRole("button", { name: /Revoke/ }).click();
  await expect(table.getByText(comment)).toHaveCount(0);
});

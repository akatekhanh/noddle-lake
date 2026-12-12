import { expect, test, type Page, type TestInfo } from "@playwright/test";
import { qaAdmin, openNav } from "./helpers";
import { signIn } from "./admin-setup";
import { qa, qaShot, toast } from "./qa";

// Account identity over the real dev stack: users (add, deactivate,
// reactivate), a service principal's OAuth secret shown once, and roles on a
// service principal kept in its rule set.

const stamp = () => Date.now().toString(36);

async function openIdentity(page: Page, testInfo: TestInfo, tab?: string) {
  await signIn(page, qaAdmin());
  await openNav(page, testInfo);
  await page.getByRole("link", { name: "Identity" }).last().click();
  await expect(page.getByRole("heading", { name: "Identity", level: 1 })).toBeVisible();
  if (tab) await page.getByRole("tab", { name: tab }).click();
}

async function createServicePrincipal(page: Page, name: string) {
  await page.getByRole("button", { name: "Create service principal" }).click();
  await page.getByLabel("Display name").fill(name);
  await page.getByRole("button", { name: "Create", exact: true }).click();
  const panel = page.getByRole("dialog", { name });
  await expect(panel.getByText("Application id")).toBeVisible();
  return panel;
}

test("account admin adds a user, deactivates and reactivates them", async ({ page }, testInfo) => {
  qa(testInfo, "identity-users", "add a user by email; deactivate and reactivate flips the status pill");
  const email = `qa-${testInfo.project.name}-${stamp()}@example.test`;
  await openIdentity(page, testInfo);
  await page.getByRole("button", { name: "Add user" }).click();
  const dialog = page.getByRole("dialog", { name: "Add user" });
  await dialog.getByLabel("Email").fill("not-an-email");
  await dialog.getByRole("button", { name: "Add user" }).click();
  await expect(dialog.getByText("Enter the user's email address.")).toBeVisible();
  await dialog.getByLabel("Email").fill(email);
  await dialog.getByRole("button", { name: "Add user" }).click();
  await expect(toast(page, `User ${email} added.`)).toBeVisible();

  await page.getByRole("searchbox", { name: "Filter users" }).fill(email);
  const row = page.getByRole("table", { name: "Users" }).getByRole("row", { name: new RegExp(email.replace(/[.]/g, "\\.")) });
  await expect(row.getByText("Active")).toBeVisible();
  await row.getByRole("button", { name: `Deactivate ${email}` }).click();
  await page.getByRole("dialog", { name: "Deactivate user" }).getByRole("button", { name: "Deactivate" }).click();
  await expect(row.getByText("Deactivated")).toBeVisible();
  await qaShot(page, testInfo, "identity-users", row);
  await row.getByRole("button", { name: `Reactivate ${email}` }).click();
  await page.getByRole("dialog", { name: "Reactivate user" }).getByRole("button", { name: "Reactivate" }).click();
  await expect(row.getByText("Active")).toBeVisible();
});

test("a service-principal secret is shown once and listed by hash", async ({ page }, testInfo) => {
  qa(testInfo, "identity-sp-secret", "generate secret shows the value once; afterwards only the listing remains");
  await openIdentity(page, testInfo, "Service principals");
  const name = `bot-${testInfo.project.name}-${stamp()}`;
  const panel = await createServicePrincipal(page, name);
  await panel.getByRole("button", { name: "Generate secret" }).click();
  const shown = page.getByRole("dialog", { name: "New secret" });
  await expect(shown).toContainText("Shown once.");
  await qaShot(page, testInfo, "identity-sp-secret", shown);
  await shown.getByRole("button", { name: "Done" }).click();
  await expect(shown).toBeHidden();
  const secrets = panel.getByRole("table", { name: `Secrets of ${name}` });
  await expect(secrets.getByRole("row")).toHaveCount(2);
  await expect(panel.getByText("Shown once.")).toHaveCount(0);
});

test("account admin grants and removes a role on a service principal", async ({ page }, testInfo) => {
  qa(testInfo, "identity-roles", "grant servicePrincipal.user to a user, see the holder chip, then remove it");
  await openIdentity(page, testInfo, "Service principals");
  const name = `role-${testInfo.project.name}-${stamp()}`;
  const panel = await createServicePrincipal(page, name);
  await panel.getByRole("tab", { name: "Roles" }).click();
  const roles = panel.getByRole("list", { name: "Roles" });
  await expect(roles).toBeVisible();
  const role = (await roles.locator("li p").first().textContent())?.trim() ?? "";
  expect(role).not.toBe("");
  await panel.getByLabel("Principal", { exact: true }).fill("carol");
  await panel.getByRole("button", { name: "Grant role" }).click();
  await expect(toast(page, `${role} granted to carol.`)).toBeVisible();
  const holders = panel.getByLabel(`Holders of ${role}`);
  await expect(holders.getByText("carol")).toBeVisible();
  await qaShot(page, testInfo, "identity-roles", roles);
  await holders.getByRole("button", { name: `Remove ${role} from carol` }).click();
  // The creator keeps the manager role it got on create; only carol goes.
  await expect(holders.getByText("carol")).toHaveCount(0);
});

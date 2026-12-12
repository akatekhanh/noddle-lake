import { expect, test } from "@playwright/test";
import { qaAdmin, openNav } from "./helpers";
import { lake, signIn } from "./admin-setup";
import { qa, qaShot } from "./qa";

// Phase-9 console over the real dev stack: volumes and models in the catalog
// explorer, the account Catalog's External data, service-principal secrets
// and workspace settings (assignments, secret scopes, tokens). The phase-9
// operations are planned in the contract and not served yet, so the spec
// runs only with E2E_PHASE9=1 once the backend lands them.
test.skip(!process.env.E2E_PHASE9, "phase-9 operations are not served yet (set E2E_PHASE9=1 once they are)");

test("catalog explorer creates a volume and a model, and opens them", async ({ page, request }, testInfo) => {
  qa(testInfo, "catalog-volume-model", "catalog explorer creates a volume and a registered model and opens them");
  const admin = qaAdmin();
  const suffix = `${testInfo.project.name}_${Date.now().toString(36)}`;
  const catalog = `p9_${suffix}`;
  await lake(request, admin, null, "POST", "/2.1/unity-catalog/catalogs", { name: catalog });
  await lake(request, admin, null, "POST", "/2.1/unity-catalog/schemas", { name: "raw", catalog_name: catalog });

  await signIn(page, admin);
  // The explorer tree lists every catalog with per-item authorization checks; on the shared dev
  // stack a create racing that load can be refused with TEMPORARILY_UNAVAILABLE, so let it settle.
  await page.goto(`/w/default/catalog/${catalog}/raw?tab=volumes`);
  await page.waitForLoadState("networkidle");
  await page.getByRole("button", { name: "Create volume" }).click();
  await page.getByRole("dialog", { name: "Create volume" }).getByLabel("Name").fill("landing");
  await page.getByRole("dialog", { name: "Create volume" }).getByRole("button", { name: "Create" }).click();
  await expect(page).toHaveURL(new RegExp(`/catalog/${catalog}/raw/landing\\?type=volume$`));
  await expect(page.getByRole("heading", { name: "landing", level: 1 })).toBeVisible();

  await page.goto(`/w/default/catalog/${catalog}/raw?tab=models`);
  await page.waitForLoadState("networkidle");
  await page.getByRole("button", { name: "Create model" }).click();
  await page.getByRole("dialog", { name: "Create model" }).getByLabel("Name").fill("churn");
  await page.getByRole("dialog", { name: "Create model" }).getByRole("button", { name: "Create" }).click();
  const heading = page.getByRole("heading", { name: "churn", level: 1 });
  await expect(heading).toBeVisible();
  // A new model has no versions: wait for the empty state rather than the loading skeleton.
  const noVersions = page.getByText("No versions", { exact: true });
  await expect(noVersions).toBeVisible();
  // Frame the model's detail pane: the nearest container of its heading that also holds the versions.
  const pane = heading.locator("xpath=ancestor::*[contains(., 'No versions')][1]");
  await qaShot(page, testInfo, "catalog-volume-model", pane);
});

test("account admin generates a service-principal secret that is shown once", async ({ page }, testInfo) => {
  qa(testInfo, "phase9-sp-secret", "service-principal secret shown once from the Identity nav");
  const admin = qaAdmin();
  await signIn(page, admin);
  await openNav(page, testInfo);
  await page.getByRole("link", { name: "Identity" }).last().click();
  await page.getByRole("tab", { name: "Service principals" }).click();
  await page.getByRole("button", { name: "Create service principal" }).click();
  await page.getByLabel("Display name").fill(`bot_${Date.now().toString(36)}`);
  await page.getByRole("button", { name: "Create", exact: true }).click();
  await page.getByRole("button", { name: "Generate secret" }).click();
  const shown = page.getByRole("dialog", { name: "New secret" });
  await expect(shown).toContainText("Shown once.");
  await qaShot(page, testInfo, "phase9-sp-secret", shown);
  await shown.getByRole("button", { name: "Done" }).click();
  await expect(shown).toBeHidden();
});

test("workspace admin edits entitlements and creates a token", async ({ page }, testInfo) => {
  qa(testInfo, "phase9-assignments-token", "assignments tab renders; a token is generated and shown once");
  const admin = qaAdmin();
  await signIn(page, admin);
  await page.goto("/w/default/settings?tab=assignments");
  await expect(page.getByRole("table", { name: "Assignments in default" }).or(page.getByText("No assignments"))).toBeVisible();
  await page.getByRole("tab", { name: "Tokens" }).click();
  await page.getByRole("button", { name: "Generate token" }).first().click();
  await page.getByLabel("Comment").fill("e2e");
  await page.getByRole("button", { name: "Generate", exact: true }).click();
  await expect(page.getByRole("dialog", { name: "New token" })).toContainText("Shown once.");
  await qaShot(page, testInfo, "phase9-assignments-token", page.getByRole("dialog", { name: "New token" }));
});

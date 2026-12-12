import { expect, test } from "@playwright/test";
import { platformAdminPrincipal } from "./helpers";
import { platformApi, signInPlatform, signInToAccount } from "./admin-setup";
import { qa, qaShot, toast } from "./qa";

// Platform console over the real dev stack: a platform admin turns an add-on
// engine on and off for an account (with the stop warning), and a hybrid
// account registers its own data plane, adds and revokes an agent.

const suffix = (project: string) => `${project}-${Date.now().toString(36)}`;

test("platform admin turns the Spark add-on on and off for an account", async ({ page, request }, testInfo) => {
  qa(testInfo, "platform-engines", "Spark add-on saves on; turning it off warns that its computes stop");
  const admin = platformAdminPrincipal();
  const name = `pe-${suffix(testInfo.project.name)}`;
  await platformApi(request, admin, "POST", "/1.0/platform/accounts", { name, first_admin: `admin-${name}` });

  await signInPlatform(page, admin);
  await page.getByRole("searchbox", { name: "Filter accounts" }).fill(name);
  await page.getByRole("table", { name: "Accounts" }).getByRole("row", { name: new RegExp(name) }).click();
  const panel = page.getByRole("dialog", { name });
  const engines = panel.getByRole("group", { name: "Engines" });
  await expect(engines.getByText("DuckDB")).toBeVisible();
  const spark = engines.getByRole("checkbox", { name: /^Spark/ });
  await expect(spark).not.toBeChecked();

  await engines.locator("label").filter({ hasText: "Spark" }).click();
  await expect(spark).toBeChecked();
  await panel.getByRole("button", { name: "Save changes" }).click();
  await expect(toast(page, `Account ${name} updated.`)).toBeVisible();
  // The saved value comes back after a reload (the open panel is in the URL).
  await page.reload();
  await expect(panel).toBeVisible();
  await expect(spark).toBeChecked();

  await engines.locator("label").filter({ hasText: "Spark" }).click();
  const warning = engines.getByRole("status").filter({ hasText: "turning off Spark" });
  await expect(warning).toBeVisible();
  await qaShot(page, testInfo, "platform-engines", engines);
  await panel.getByRole("button", { name: "Save changes" }).click();
  await expect(toast(page, `Account ${name} updated.`)).toBeVisible();
  await expect(warning).toHaveCount(0);
});

test("a hybrid account registers a data plane, adds and revokes an agent", async ({ page, request }, testInfo) => {
  qa(testInfo, "data-planes-hybrid", "hybrid account registers a customer data plane, adds an agent and revokes it");
  const admin = platformAdminPrincipal();
  const name = `ph-${suffix(testInfo.project.name)}`;
  const first = `admin-${name}`;
  await platformApi(request, admin, "POST", "/1.0/platform/accounts", { name, first_admin: first, deployment_mode: "hybrid" });

  await signInToAccount(page, name, first);
  await page.goto("/account/data-planes");
  await expect(page.getByRole("heading", { name: "Data planes", level: 1 })).toBeVisible();
  await expect(page.getByText("Hybrid", { exact: true })).toBeVisible();

  const plane = `dp-${Date.now().toString(36)}`;
  const agent = `agent-${name}`;
  await page.getByRole("button", { name: "Register data plane" }).click();
  const dialog = page.getByRole("dialog", { name: "Register data plane" });
  await dialog.getByLabel("Name").fill(plane);
  await dialog.getByLabel("First agent identity").fill(agent);
  await dialog.getByLabel("Query gateway URL").fill("not a url");
  await dialog.getByRole("button", { name: "Register" }).click();
  await expect(dialog.getByText("Enter an http(s) URL, or leave it empty.")).toBeVisible();
  await dialog.getByLabel("Query gateway URL").fill("https://gateway.example.test");
  await dialog.getByRole("button", { name: "Register" }).click();
  await expect(dialog).toBeHidden();

  const agents = page.getByRole("table", { name: `Agents of ${plane}` });
  await expect(agents.getByText(agent)).toBeVisible();
  await page.getByRole("button", { name: `Add agent to ${plane}` }).click();
  const add = page.getByRole("dialog", { name: "Add agent" });
  await add.getByLabel("Agent identity").fill(`${agent}-2`);
  await add.getByRole("button", { name: "Add", exact: true }).click();
  await expect(agents.getByText(`${agent}-2`)).toBeVisible();

  await agents.getByRole("button", { name: `Revoke ${agent}-2` }).click();
  await page.getByRole("dialog", { name: "Revoke agent" }).getByRole("button", { name: "Revoke" }).click();
  await expect(toast(page, `Agent ${agent}-2 revoked.`)).toBeVisible();
  await qaShot(page, testInfo, "data-planes-hybrid", page.locator("section").filter({ has: page.getByRole("heading", { name: "Registered data planes" }) }));
});

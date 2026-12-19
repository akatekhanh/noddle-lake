import { expect, test, type APIRequestContext } from "@playwright/test";
import { METASTORE } from "./helpers";
import { qa, qaShot } from "./qa";
import { pick } from "./qa-ai";
import { bootstrapAccount } from "./tenant";
import { at, signInPersona, useWorkspaceHost, WORKSPACE } from "./workspace-host";

// Dashboards (phase 15, P15c) against the dev personas in workspace
// analytics: data-engineer builds a uniquely titled dashboard (warehouse
// analytics-wh, one dataset over demo.sales.orders, a table widget), saves
// and publishes it, views it, opens Share, and deletes it through the UI;
// an afterEach deletes it through the API if a step failed. Suggest a chart
// needs a chat default the workspace has not: it is disabled with the reason.

test.setTimeout(240_000);

const created: string[] = [];

/** The dashboards API as `principal` of the dev account in analytics. */
async function deleteDashboard(request: APIRequestContext, id: string) {
  await request.delete(`${METASTORE}/api/1.0/lake/dashboards/${id}`, {
    headers: { authorization: `Bearer dev:data-engineer@${bootstrapAccount()}/${WORKSPACE}` },
  });
}

test.beforeEach(async ({ request, baseURL }) => {
  await useWorkspaceHost(request, baseURL);
});

test.afterEach(async ({ request }) => {
  // Cleanup when the UI delete was not reached; a 404 (already deleted) is fine.
  for (const id of created.splice(0)) await deleteDashboard(request, id);
});

test("data-engineer builds, publishes, views, shares and deletes a dashboard", async ({ page }, testInfo) => {
  qa(testInfo, "dashboards", "New dashboard: warehouse, dataset over demo.sales.orders run in preview, table widget, Save, Publish, viewer shows the published table, Share dialog, Delete");
  const title = `e2e dash ${testInfo.project.name} ${Date.now().toString(36)}`;
  await signInPersona(page, "data-engineer");
  await page.goto(at("/dashboards"));
  await expect(page.getByRole("heading", { name: "Dashboards", level: 1 })).toBeVisible({ timeout: 30_000 });
  await page.getByRole("button", { name: "New dashboard" }).first().click();
  await page.waitForURL(/\/dashboards\/[0-9a-f-]{36}\/edit$/, { timeout: 30_000 });
  const id = /\/dashboards\/([0-9a-f-]{36})\/edit$/.exec(page.url())![1];
  created.push(id);
  await page.getByRole("textbox", { name: "Dashboard title" }).fill(title);

  // Settings: the warehouse every dataset runs on (as the viewer).
  const editor = page.getByRole("tablist", { name: "Editor" });
  await editor.getByRole("tab", { name: "Settings" }).click();
  await pick(page, page.getByRole("combobox", { name: "SQL warehouse" }), /analytics-wh/);

  // Datasets: one query, previewed on the warehouse; Suggest a chart says why it is off.
  await editor.getByRole("tab", { name: /^Datasets/ }).click();
  await page.getByRole("button", { name: "Add dataset" }).click();
  await page.getByLabel("SQL", { exact: true }).fill("select region, count(*) as orders from demo.sales.orders group by region order by region");
  await page.getByRole("button", { name: "Run", exact: true }).click();
  const preview = page.getByRole("table", { name: /^Preview of / });
  await expect(preview).toBeVisible({ timeout: 180_000 });
  const suggest = page.getByRole("button", { name: /Suggest a chart/ });
  await expect(suggest).toBeDisabled();
  await expect(page.getByText("No default chat endpoint is set for this workspace", { exact: false }).first()).toBeAttached();
  await qaShot(page, testInfo, "dashboards-dataset", [preview, suggest]);

  // Layout: a table widget over that dataset.
  await editor.getByRole("tab", { name: /^Layout/ }).click();
  await page.getByRole("button", { name: "Add widget" }).click();
  await page.getByRole("menuitem", { name: "Table" }).click();
  const builder = page.getByRole("dialog", { name: /^Widget/ });
  await expect(builder).toBeVisible();
  await builder.getByRole("button", { name: /^(Apply|Done|Save)/ }).last().click();
  await expect(builder).toBeHidden();

  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByText("Unpublished changes")).toBeVisible({ timeout: 30_000 });
  await page.getByRole("button", { name: "Publish", exact: true }).click();
  await expect(page.getByText("Published", { exact: true }).first()).toBeVisible({ timeout: 30_000 });

  // The viewer shows the published version, its rows queried as the viewer.
  await page.goto(at(`/dashboards/${id}`));
  await expect(page.getByRole("heading", { name: title, level: 1 })).toBeVisible({ timeout: 30_000 });
  await expect(page.getByText("Published", { exact: true }).first()).toBeVisible();
  const main = page.getByRole("main");
  await expect(main.getByRole("table").first()).toBeVisible({ timeout: 180_000 });
  await qaShot(page, testInfo, "dashboards", [page.getByRole("heading", { name: title, level: 1 }), main.getByRole("table").first()]);

  await page.getByRole("button", { name: "Share" }).click();
  const share = page.getByRole("dialog", { name: `Share ${title}` });
  await expect(share).toBeVisible();
  await qaShot(page, testInfo, "dashboards-share", share);
  await page.keyboard.press("Escape");

  // Delete through the editor.
  await page.goto(at(`/dashboards/${id}/edit`));
  await page.getByRole("button", { name: "Delete dashboard" }).click();
  await page.getByRole("dialog", { name: `Delete ${title}?` }).getByRole("button", { name: "Delete dashboard" }).click();
  await page.waitForURL(/\/dashboards$/);
  await expect(page.getByRole("link", { name: title })).toHaveCount(0);
  created.splice(created.indexOf(id), 1);
});

test("a dashboard not shared with the caller reads as not found", async ({ page }, testInfo) => {
  qa(testInfo, "dashboards-viewer", "Viewer opening a dashboard it holds no CAN_VIEW on (or a missing one) gets 'Dashboard not found', never a raw error");
  await signInPersona(page, "viewer");
  await page.goto(at("/dashboards/00000000-0000-4000-8000-000000000000"));
  await expect(page.getByText("Dashboard not found")).toBeVisible({ timeout: 30_000 });
  await qaShot(page, testInfo, "dashboards-viewer", page.getByText("Dashboard not found"));
});

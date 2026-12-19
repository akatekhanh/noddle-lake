import { expect, test, type APIRequestContext } from "@playwright/test";
import { METASTORE } from "./helpers";
import { qa, qaShot } from "./qa";
import { pick } from "./qa-ai";
import { bootstrapAccount } from "./tenant";
import { at, signInPersona, useWorkspaceHost, WORKSPACE } from "./workspace-host";

// Q&A spaces (phase 16, P16a) and the MCP servers page (P16b) against the
// dev personas in workspace analytics. data-engineer creates a uniquely
// titled space over demo.sales.orders on analytics-wh, opens it and deletes
// it through the UI (an afterEach deletes it through the API if a step
// failed). The workspace has no chat default endpoint, so asking is
// disabled with the reason; no model is called.

test.setTimeout(180_000);

const created: string[] = [];

async function deleteSpace(request: APIRequestContext, id: string) {
  await request.delete(`${METASTORE}/api/1.0/lake/qa-spaces/${id}`, {
    headers: { authorization: `Bearer dev:data-engineer@${bootstrapAccount()}/${WORKSPACE}` },
  });
}

test.beforeEach(async ({ request, baseURL }) => {
  await useWorkspaceHost(request, baseURL);
});

test.afterEach(async ({ request }) => {
  for (const id of created.splice(0)) await deleteSpace(request, id);
});

test("data-engineer creates a Q&A space; asking says why it is unavailable; the space is deleted", async ({ page }, testInfo) => {
  qa(testInfo, "qa-spaces", "New Q&A space over demo.sales.orders on analytics-wh: the space page with its tabs; the chat says asking is not available (no chat endpoint) instead of failing; Share and Delete");
  const title = `e2e space ${testInfo.project.name} ${Date.now().toString(36)}`;
  await signInPersona(page, "data-engineer");
  await page.goto(at("/qa"));
  await expect(page.getByRole("heading", { name: "Q&A spaces", level: 1 })).toBeVisible({ timeout: 30_000 });
  await page.getByRole("button", { name: "New space" }).first().click();
  const dialog = page.getByRole("dialog", { name: "New Q&A space" });
  await expect(dialog.getByRole("button", { name: "Create space" })).toBeDisabled();
  await dialog.getByRole("textbox", { name: "Title" }).fill(title);
  await pick(page, dialog.getByRole("combobox", { name: "SQL warehouse" }), /analytics-wh/);
  await dialog.getByRole("textbox", { name: "Full name" }).fill("demo.sales.orders");
  await dialog.getByRole("button", { name: "Add", exact: true }).click();
  await expect(dialog).toContainText("demo.sales.orders");
  await qaShot(page, testInfo, "qa-spaces-create", dialog);
  await dialog.getByRole("button", { name: "Create space" }).click();

  await page.waitForURL(/\/qa\/[0-9a-f-]{36}/, { timeout: 30_000 });
  const id = /\/qa\/([0-9a-f-]{36})/.exec(page.url())![1];
  created.push(id);
  await expect(page.getByRole("heading", { name: title, level: 1 })).toBeVisible({ timeout: 30_000 });
  await expect(page.getByRole("tablist", { name: "Space" }).getByRole("tab", { name: /^Chat/ })).toBeVisible();
  const chat = page.getByRole("region", { name: "Chat" });
  await expect(chat.getByText("Asking is not available")).toBeVisible({ timeout: 30_000 });
  await qaShot(page, testInfo, "qa-spaces", [page.getByRole("heading", { name: title, level: 1 }), chat.getByText("Asking is not available")]);

  await page.getByRole("button", { name: "Share" }).click();
  await expect(page.getByRole("dialog", { name: new RegExp(`^Share ${title}`) })).toBeVisible();
  await page.keyboard.press("Escape");

  await page.getByRole("button", { name: "Delete", exact: true }).click();
  await page.getByRole("dialog", { name: `Delete ${title}?` }).getByRole("button", { name: "Delete space" }).click();
  await page.waitForURL(/\/qa$/);
  await expect(page.getByRole("link", { name: title })).toHaveCount(0);
  created.splice(created.indexOf(id), 1);
});

test("the MCP tools preview lists execute_sql for a caller with a warehouse", async ({ page }, testInfo) => {
  qa(testInfo, "mcp", "MCP servers as data-engineer (CAN_MANAGE on analytics-wh): the SQL scope's tools/list shows execute_sql with its parameters");
  await signInPersona(page, "data-engineer");
  await page.goto(at("/mcp"));
  await expect(page.getByRole("heading", { name: "MCP servers", level: 1 })).toBeVisible({ timeout: 30_000 });
  await expect(page.getByRole("radiogroup", { name: "Scope" }).getByRole("radio", { name: "SQL" })).toBeChecked();
  const tools = page.getByRole("table", { name: "Tools of this MCP server" });
  const row = tools.getByRole("row", { name: /^execute_sql / });
  await expect(row).toBeVisible({ timeout: 30_000 });
  await expect(row).toContainText("statement: string");
  await qaShot(page, testInfo, "mcp", [page.getByRole("heading", { name: "Tools you get", level: 2 }), tools]);
});

import { expect, test, type Page } from "@playwright/test";
import { qa, qaShot } from "./qa";
import { at, signInPersona, useWorkspaceHost } from "./workspace-host";

// The SQL editor's access cues and AI helpers (architecture.yaml#web_app.access_cues
// sql_editor and refusals; phases 14-15) against the dev personas in
// workspace analytics: the linter marks demo.sales.orders for viewer (no
// SELECT) before the run, the gateway's refusal reads as a friendly cue,
// AI functions complete with their signature, and the assistant panel
// (Cmd/Ctrl+I) says why it cannot answer when the workspace has no chat
// default. Read-only statements only; no model output is asserted.

test.setTimeout(240_000);

test.beforeEach(async ({ request, baseURL }) => {
  await useWorkspaceHost(request, baseURL);
});

async function openSql(page: Page) {
  await page.goto(at("/sql"));
  await expect(page.getByRole("heading", { name: "SQL", level: 1 })).toBeVisible({ timeout: 30_000 });
  await expect(page.getByRole("combobox", { name: "Warehouse" })).toContainText("analytics-wh", { timeout: 30_000 });
  const editor = page.getByLabel("SQL", { exact: true });
  await editor.fill("");
  return editor;
}

const ORDERS = "select * from demo.sales.orders limit 5";

test("viewer: the linter marks a table without SELECT, and the refusal names the privilege", async ({ page }, testInfo) => {
  qa(testInfo, "sql-lint-refusal", "Viewer: demo.sales.orders is marked before the run (1 table without access); Run shows 'Permission denied - You don't have SELECT on demo.sales.orders' with a link to the table");
  await signInPersona(page, "viewer");
  const editor = await openSql(page);
  await editor.click();
  await page.keyboard.type(ORDERS, { delay: 10 });
  const cue = page.getByText("1 table without access");
  await expect(cue).toBeVisible({ timeout: 30_000 });
  await expect(page.locator(".cm-lintRange").first()).toBeAttached();
  await qaShot(page, testInfo, "sql-lint", [editor, cue]);

  await page.getByRole("button", { name: "Run", exact: true }).click();
  const refusal = page.getByRole("alert", { name: "Permission denied" });
  await expect(refusal).toBeVisible({ timeout: 120_000 });
  await expect(refusal).toContainText("You don't have SELECT on demo.sales.orders");
  await expect(refusal.getByRole("link", { name: "Open demo.sales.orders in Catalog explorer" })).toHaveAttribute("href", /\/catalog\/demo\/sales\/orders$/);
  await expect(page.getByRole("table", { name: "Query results" })).toHaveCount(0);
  await qaShot(page, testInfo, "sql-lint-refusal", refusal);
});

test("analyst: no access cue on a table it may read", async ({ page }, testInfo) => {
  qa(testInfo, "sql-lint-analyst", "Analyst (SELECT on demo.sales): the same statement gets no lint mark and no 'without access' cue");
  await signInPersona(page, "analyst");
  const editor = await openSql(page);
  await editor.click();
  await page.keyboard.type(ORDERS, { delay: 10 });
  // Lints settle after a pause; then the statement is still unmarked.
  await page.waitForTimeout(2_000);
  await expect(page.getByText(/table(s)? without access/)).toHaveCount(0);
  await expect(page.locator(".cm-lintRange")).toHaveCount(0);
  await qaShot(page, testInfo, "sql-lint-analyst", editor);
});

test("AI functions complete with their signature", async ({ page }, testInfo) => {
  qa(testInfo, "sql-ai-complete", "Typing ai_ lists the AI task functions; after ai_gen( the signature help shows ai_gen(prompt VARCHAR) -> VARCHAR");
  await signInPersona(page, "data-engineer");
  const editor = await openSql(page);
  await editor.click();
  await page.keyboard.type("select ai_", { delay: 30 });
  const list = page.getByRole("listbox", { name: "Suggestions" });
  for (const fn of ["ai_query", "ai_gen", "ai_classify", "ai_similarity"]) {
    await expect(list.getByRole("option", { name: new RegExp(`^${fn} `) })).toBeVisible({ timeout: 30_000 });
  }
  // Each option reads its kind once ("ai_gen AI function", not "ai_gen AI function function").
  await expect(list.getByRole("option", { name: "ai_gen AI function", exact: true })).toBeVisible();
  await qaShot(page, testInfo, "sql-ai-complete", [editor, list]);
  await page.keyboard.press("Escape");
  await page.keyboard.type("gen(", { delay: 30 });
  await expect(page.getByRole("code").filter({ hasText: "ai_gen(prompt VARCHAR) -> VARCHAR" })).toBeVisible();
  await expect(page.getByText("Calls AI functions")).toBeVisible();
});

test("the assistant panel opens with Cmd/Ctrl+I and says why it cannot answer", async ({ page }, testInfo) => {
  qa(testInfo, "sql-assistant", "Cmd/Ctrl+I toggles the SQL assistant panel; without a chat default endpoint it names the setting to change");
  await signInPersona(page, "data-engineer");
  const editor = await openSql(page);
  await editor.click();
  const panel = page.getByRole("complementary", { name: "SQL assistant" });
  // The shortcut is bound once the editor chunk has loaded (lazily, slow under next dev): press until it is.
  await expect(async () => {
    if (!(await panel.isVisible())) await page.keyboard.press("ControlOrMeta+i");
    await expect(panel).toBeVisible({ timeout: 2_000 });
  }).toPass({ timeout: 30_000 });
  await expect(page.getByRole("button", { name: "Assistant", exact: true })).toHaveAttribute("aria-pressed", "true");
  await expect(panel.getByRole("note")).toContainText("no chat default endpoint");
  await expect(panel.getByRole("note")).toContainText("Settings > AI functions");
  await qaShot(page, testInfo, "sql-assistant", panel);
  await panel.getByRole("button", { name: "Close assistant" }).click();
  await expect(panel).toBeHidden();
});

import { expect, test, type APIRequestContext } from "@playwright/test";
import { createTable, qaAdmin } from "./helpers";
import { signIn } from "./admin-setup";
import { qa, qaShot, toast } from "./qa";
import { ai, endpointReady, externalEndpoint, freshWorkspace, pick, providerConnection, stamp, startFakeProvider, type FakeProvider } from "./qa-ai";

// AI features of phases 14-16 that call a chat model, over the real dev
// stack in a fresh QA-tenant workspace with a fake OpenAI-compatible
// provider on loopback: the workspace's AI function defaults (Settings), the
// SQL assistant, Draft descriptions on a table, and the MCP servers page.
// What is asserted is the wiring - which request reaches the provider
// through the AI gateway and what the console does with it - never the
// quality of a model's answer.

test.setTimeout(240_000);

let provider: FakeProvider;

test.beforeEach(async () => {
  provider = await startFakeProvider();
});

test.afterEach(async () => {
  await provider.close();
});

/** A workspace with a READY chat endpoint behind the fake provider. */
async function aiWorkspace(request: APIRequestContext, prefix: string, s: string) {
  const ws = await freshWorkspace(request, `${prefix}_${s}`);
  const endpoint = `chat_${s}`;
  await providerConnection(request, ws, `p_${s}`, provider.baseUrl);
  await externalEndpoint(request, ws, endpoint, `p_${s}`);
  await endpointReady(request, ws, endpoint);
  const me = await ai(request, ws, "GET", "/1.0/lake/me");
  return { ws, endpoint, id: me.workspace_id as string };
}

/** The user message texts the provider received on chat completions. */
function prompts(): string {
  return provider.calls
    .filter((c) => c.path === "/v1/chat/completions")
    .map((c) => JSON.stringify(c.body.messages ?? c.body.prompt ?? ""))
    .join("\n");
}

test("a workspace admin sets the AI function defaults, and the SQL assistant answers through them", async ({ page, request }, testInfo) => {
  qa(testInfo, "ai-functions-assistant", "Settings > AI functions: chat default saved (stored through the API); the SQL assistant then names that endpoint, sends the question through the AI gateway and shows the answer without running anything");
  const { ws, endpoint, id } = await aiWorkspace(request, "aia", stamp(testInfo));
  await signIn(page, qaAdmin());

  await page.goto(`/w/${ws}/settings?tab=ai-functions`);
  const panel = page.getByRole("tabpanel", { name: "AI functions" });
  await expect(panel.getByRole("heading", { name: "AI functions in SQL" })).toBeVisible({ timeout: 30_000 });
  await expect(panel.getByRole("button", { name: "Save" })).toBeDisabled();
  await pick(page, panel.getByRole("combobox", { name: "Chat endpoint" }), new RegExp(`^${endpoint}`));
  await panel.getByRole("button", { name: "Save" }).click();
  await expect(toast(page, "AI function defaults saved.")).toBeVisible();
  expect((await ai(request, ws, "GET", `/1.0/lake/workspaces/${id}/ai-functions`)).chat_endpoint).toBe(endpoint);
  await qaShot(page, testInfo, "ai-functions", panel.getByRole("combobox", { name: "Chat endpoint" }));

  await page.goto(`/w/${ws}/sql`);
  await expect(page.getByRole("heading", { name: "SQL", level: 1 })).toBeVisible({ timeout: 30_000 });
  await page.getByRole("button", { name: "Assistant", exact: true }).click();
  const assistant = page.getByRole("complementary", { name: "SQL assistant" });
  await expect(assistant).toContainText(`Answers from ${endpoint}`);
  await assistant.getByRole("textbox", { name: "Message to the assistant" }).fill("count orders by region");
  await assistant.getByRole("button", { name: "Send" }).click();
  const conversation = assistant.getByRole("list", { name: "Assistant conversation" });
  await expect(conversation.getByRole("listitem", { name: "Assistant" })).toContainText("fake answer: count orders by region", { timeout: 60_000 });
  expect(prompts()).toContain("count orders by region");
  // The assistant never runs SQL by itself.
  await expect(page.getByRole("table", { name: "Query results" })).toHaveCount(0);
  await qaShot(page, testInfo, "ai-functions-assistant", assistant);
});

test("Draft descriptions sends the table's metadata to the picked endpoint and saves nothing by itself", async ({ page, request }, testInfo) => {
  qa(testInfo, "draft-descriptions", "Draft descriptions on a table the admin owns: endpoint picked, the prompt that reaches the provider names the table and its columns; the table's comment is unchanged until accepted");
  const s = stamp(testInfo);
  const { ws, endpoint } = await aiWorkspace(request, "aid", s);
  const catalog = `dd_${s}`;
  await ai(request, ws, "POST", "/2.1/unity-catalog/catalogs", { name: catalog });
  await ai(request, ws, "POST", "/2.1/unity-catalog/schemas", { name: "sales", catalog_name: catalog });
  await createTable(request, qaAdmin(), catalog, "sales", "orders");

  await signIn(page, qaAdmin());
  await page.goto(`/w/${ws}/catalog/${catalog}/sales/orders`);
  await expect(page.getByRole("heading", { name: "orders", level: 1 })).toBeVisible({ timeout: 60_000 });
  await page.getByRole("button", { name: "Draft descriptions" }).click();
  const dialog = page.getByRole("dialog", { name: "Draft descriptions" });
  await expect(dialog).toContainText(`${catalog}.sales.orders`);
  const draft = dialog.getByRole("button", { name: "Draft", exact: true });
  await pick(page, dialog.getByRole("combobox", { name: "Serving endpoint" }), new RegExp(`^${endpoint}`));
  await draft.click();
  await expect.poll(() => prompts(), { timeout: 60_000 }).toContain("orders");
  expect(prompts()).toContain("region");
  // The answer comes back as proposals to review; nothing is saved until accepted.
  const proposals = dialog.getByRole("list", { name: "Proposed descriptions" });
  await expect(proposals).toBeVisible({ timeout: 60_000 });
  await expect(dialog).toContainText(`proposed by ${endpoint}`);
  await expect(dialog.getByRole("button", { name: /^Save \d+ descriptions?$/ })).toBeVisible();
  await qaShot(page, testInfo, "draft-descriptions", dialog);
  const table = await ai(request, ws, "GET", `/2.1/unity-catalog/tables/${catalog}.sales.orders`);
  expect(table.comment ?? null).toBeNull();
});

test("the MCP servers page shows each scope's URL, and tools/list is trimmed to the caller", async ({ page, request }, testInfo) => {
  qa(testInfo, "mcp-trimmed", "MCP servers in a workspace without a SQL warehouse: SQL scope URL with copy and client configuration; the tools preview (tools/list as the caller) is empty and names CAN_USE on a SQL warehouse; the Functions scope asks for a schema");
  const { ws } = await aiWorkspace(request, "aim", stamp(testInfo));
  await signIn(page, qaAdmin());
  await page.goto(`/w/${ws}/mcp`);
  await expect(page.getByRole("heading", { name: "MCP servers", level: 1 })).toBeVisible({ timeout: 30_000 });
  const scope = page.getByRole("radiogroup", { name: "Scope" });
  await expect(scope.getByRole("radio", { name: "SQL" })).toBeChecked();
  await expect(page.getByText(/\/api\/1\.0\/ai\/mcp\/sql$/).first()).toBeVisible();
  await expect(page.getByRole("button", { name: "Copy server url" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Copy client configuration" })).toBeVisible();
  // No warehouse here: execute_sql is trimmed from tools/list, and the preview says what it needs.
  const none = page.getByText("No tools you can run here");
  await expect(none).toBeVisible({ timeout: 30_000 });
  await expect(page.getByText("CAN_USE on a SQL warehouse", { exact: false }).first()).toBeVisible();
  await expect(page.getByRole("table", { name: "Tools of this MCP server" })).toHaveCount(0);
  await qaShot(page, testInfo, "mcp-trimmed", [page.getByRole("heading", { name: "Server", level: 2 }), none]);
  await scope.getByRole("radio", { name: "Functions" }).click();
  await expect(scope.getByRole("radio", { name: "Functions" })).toBeChecked();
  await expect(page.getByRole("main")).toContainText(/schema/i);
});

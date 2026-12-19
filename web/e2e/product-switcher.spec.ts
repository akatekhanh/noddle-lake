import { expect as baseExpect, test, type Page, type TestInfo } from "@playwright/test";
import { qaAdmin, isMobile, openNav, platformAdminPrincipal } from "./helpers";
import { accountApi, platformApi, signIn, signInToAccount } from "./admin-setup";
import { qa, qaShot } from "./qa";
import { ai, dataToken, freshWorkspace, providerConnection, stamp, startFakeProvider } from "./qa-ai";

// The workspace console's product switcher (business-spec products,
// architecture.yaml web_app.consoles[workspace].products) over the real dev
// stack: Lakehouse and AI show different navigation, switching to a product
// that lacks the current area opens its home, a deep link selects its
// product and the choice is remembered; a lakehouse-only account shows no
// switcher. Also the AI gateway overview with real usage counts.

// next dev compiles a route on its first visit; give first paints room.
const expect = baseExpect.configure({ timeout: 15_000 });

const LAKEHOUSE_ONLY = ["Jobs", "SQL", "Databases", "Workflows", "Query insights"];
const AI_ONLY = ["Models", "Model serving", "AI gateway", "Vector search", "Feature tables", "Playground"];

/** The sidebar: the desktop aside, or the phone drawer (opened when needed). */
async function sidebar(page: Page, testInfo: TestInfo) {
  if (!isMobile(testInfo)) return page.getByRole("complementary", { name: "Sidebar" });
  const drawer = page.getByRole("dialog", { name: "Navigation" });
  if (!(await drawer.isVisible())) await openNav(page, testInfo);
  return drawer;
}

async function expectNav(page: Page, testInfo: TestInfo, shown: string[], hidden: string[]) {
  const nav = (await sidebar(page, testInfo)).getByRole("navigation", { name: "Areas" });
  for (const label of shown) await expect(nav.getByRole("link", { name: label, exact: true })).toBeVisible();
  for (const label of hidden) await expect(nav.getByRole("link", { name: label, exact: true })).toHaveCount(0);
}

async function product(page: Page, testInfo: TestInfo, name: "Lakehouse" | "AI") {
  return (await sidebar(page, testInfo)).getByRole("group", { name: "Product" }).getByRole("button", { name });
}

test("switching between Lakehouse and AI changes the navigation and the landing page", async ({ page, request }, testInfo) => {
  qa(testInfo, "product-switcher", "Product switcher swaps the Lakehouse and AI navigation, opens the product's home, follows deep links and remembers the choice");
  const ws = await freshWorkspace(request, `psw_${stamp(testInfo)}`);
  await signIn(page, qaAdmin());
  await page.goto(`/w/${ws}/jobs`);
  await expect(page.getByRole("heading", { name: "Jobs", level: 1 })).toBeVisible();
  await expect(await product(page, testInfo, "Lakehouse")).toHaveAttribute("aria-pressed", "true");
  await expectNav(page, testInfo, ["Catalog", ...LAKEHOUSE_ONLY], AI_ONLY);

  // Jobs is not an AI area: switching opens the AI home (its first area).
  await (await product(page, testInfo, "AI")).click();
  await expect(page).toHaveURL(new RegExp(`/w/${ws}/catalog$`));
  await expect(await product(page, testInfo, "AI")).toHaveAttribute("aria-pressed", "true");
  await expect(await product(page, testInfo, "Lakehouse")).toHaveAttribute("aria-pressed", "false");
  await expectNav(page, testInfo, ["Catalog", "Compute", "Settings", ...AI_ONLY], LAKEHOUSE_ONLY);
  await qaShot(page, testInfo, "product-switcher", await sidebar(page, testInfo));

  await (await sidebar(page, testInfo)).getByRole("link", { name: "Model serving", exact: true }).click();
  await expect(page).toHaveURL(new RegExp(`/w/${ws}/serving$`));
  await expect(page.getByRole("heading", { name: "Model serving", level: 1 })).toBeVisible();

  // The choice is remembered on a shared area after a reload.
  await page.goto(`/w/${ws}/catalog`);
  await expect(await product(page, testInfo, "AI")).toHaveAttribute("aria-pressed", "true");

  // Catalog is in both products: switching keeps the page.
  await (await product(page, testInfo, "Lakehouse")).click();
  await expect(page).toHaveURL(new RegExp(`/w/${ws}/catalog$`));
  await expectNav(page, testInfo, LAKEHOUSE_ONLY, AI_ONLY);

  // A deep link into an AI area selects AI.
  await page.goto(`/w/${ws}/playground`);
  await expect(page.getByRole("heading", { name: "Playground", level: 1 })).toBeVisible();
  await expect(await product(page, testInfo, "AI")).toHaveAttribute("aria-pressed", "true");
  await expectNav(page, testInfo, AI_ONLY, LAKEHOUSE_ONLY);
});

test("a lakehouse-only account shows no switcher and refuses AI areas", async ({ page, request }, testInfo) => {
  qa(testInfo, "product-switcher-lakehouse-only", "Without the AI product the switcher is hidden and an AI area says the AI platform is not enabled");
  const s = stamp(testInfo).replaceAll("_", "-");
  const account = `ps-${s}`;
  const admin = `admin-${s}`;
  await platformApi(request, platformAdminPrincipal(), "POST", "/1.0/platform/accounts", { name: account, first_admin: admin, products: ["lakehouse"] });
  const me = await (await accountApi(request, account, admin, "GET", "/1.0/lake/me")).json();
  const ws = (me.workspaces as { name: string }[])[0]!.name;

  await signInToAccount(page, account, admin);
  await page.goto(`/w/${ws}/serving`);
  const refused = page.getByText("The AI platform is not enabled for this workspace");
  await expect(refused).toBeVisible();
  const side = await sidebar(page, testInfo);
  await expect(side.getByRole("group", { name: "Product" })).toHaveCount(0);
  await expectNav(page, testInfo, ["Catalog", "Jobs"], AI_ONLY);
  if (isMobile(testInfo)) await page.keyboard.press("Escape");
  await qaShot(page, testInfo, "product-switcher-lakehouse-only", page.locator("main"));
});

test("the AI gateway overview shows endpoints, limits, usage and provider connections", async ({ page, request }, testInfo) => {
  qa(testInfo, "ai-gateway-overview", "AI gateway page lists the endpoint with its rate limit, last-24-hours usage counts and the provider connection");
  const provider = await startFakeProvider();
  try {
    const s = stamp(testInfo);
    const ws = await freshWorkspace(request, `agw_${s}`);
    const connection = `gw_${s}`;
    const name = `gw_${s}`;
    await providerConnection(request, ws, connection, provider.baseUrl);
    await ai(request, ws, "POST", "/1.0/lake/serving-endpoints", {
      name,
      served_entities: [{ name: "primary", entity_name: connection, external_model: { connection, provider_model: "fake-chat", task: "chat" } }],
      rate_limits: [{ key: "endpoint", calls: 60, renewal_period: "minute" }],
    });
    // One call through the AI gateway, as a client SDK would make it.
    const token = await dataToken(request, ws);
    const call = await request.post(`${token.ai_gateway_url}/api/1.0/ai/v1/chat/completions`, {
      headers: { authorization: `Bearer ${token.token}` },
      data: { model: name, messages: [{ role: "user", content: "ping" }] },
    });
    expect(call.status(), await call.text()).toBe(200);
    const now = Date.now();
    await expect
      .poll(async () => {
        const usage = await ai(request, ws, "GET", `/1.0/lake/serving-endpoints/${name}/usage?start_time=${now - 3_600_000}&end_time=${now + 60_000}`);
        return (usage.buckets as { requests?: number }[]).reduce((n, b) => n + (b.requests ?? 0), 0);
      }, { timeout: 60_000 })
      .toBeGreaterThanOrEqual(1);

    await signIn(page, qaAdmin());
    await page.goto(`/w/${ws}/ai-gateway`);
    await expect(page.getByRole("heading", { name: "AI gateway", level: 1 })).toBeVisible();
    if (!isMobile(testInfo)) await expect(await product(page, testInfo, "AI")).toHaveAttribute("aria-pressed", "true");
    const table = page.getByRole("table", { name: "Gateway settings by endpoint" });
    const row = table.getByRole("row").filter({ hasText: name });
    await expect(row).toContainText("60 calls a minute per endpoint");
    await expect(row.getByRole("link", { name: `Gateway settings of ${name}` })).toHaveAttribute("href", `/w/${ws}/serving/${name}?tab=gateway`);
    // The usage stat tiles: label, then the value.
    const usage = page.getByRole("region", { name: "Usage, last 24 hours" });
    await expect(usage).toContainText(/Requests 24 h\s*1(?!\d)/);
    await expect(usage).toContainText(/Tokens 24 h\s*12(?!\d)/);
    await expect(page.getByText(/api\/1\.0\/ai\/v1/).first()).toBeVisible();
    const connections = page.getByRole("list", { name: "Provider connections" });
    await expect(connections).toContainText(connection);
    // The shared dev metastore lists many connections, so frame this run's connection row: the
    // listing that used to fail. The endpoint, limit and usage assertions above stay in the test.
    await qaShot(page, testInfo, "ai-gateway-overview", connections.getByRole("listitem").filter({ hasText: connection }));
  } finally {
    await provider.close();
  }
});

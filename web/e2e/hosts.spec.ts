import { expect, test, type APIRequestContext, type Page } from "@playwright/test";
import { adminPrincipal, METASTORE, platformAdminPrincipal } from "./helpers";

// One host per console (architecture.yaml#web_app.hosts) over the real dev
// stack. Runs only when the console was started with LAKE_WEB_DOMAIN
// (dev/up.sh does by default): set E2E_WEB_DOMAIN to that domain, e.g.
//   E2E_WEB_DOMAIN=localhost E2E_BASE_URL=http://localhost:3470 npx playwright test hosts
// Needs the dev personas (dev/seed-personas.sh): admin, analyst and acme-admin.
const DOMAIN = process.env.E2E_WEB_DOMAIN;
test.skip(!DOMAIN, "E2E_WEB_DOMAIN is not set: the console under test serves every console on one host");

const base = new URL(process.env.E2E_BASE_URL ?? "http://localhost:3470");
const PORT = base.port ? `:${base.port}` : "";
const origin = (label: string) => `${base.protocol}//${label}.${DOMAIN}${PORT}`;
const PLATFORM = () => origin("platform");
const ACCOUNT = (account: string) => origin(`${account}.admin`);
const WORKSPACE = "analytics";
const DEV_ACCOUNT = process.env.E2E_DEV_ACCOUNT ?? "dev";

/** The workspace host label of `workspace`, read from the metastore as the dev admin. */
async function deploymentName(request: APIRequestContext, workspace: string): Promise<string> {
  const response = await request.get(`${METASTORE}/api/1.0/lake/me`, { headers: { authorization: `Bearer dev:${adminPrincipal()}` } });
  expect(response.ok()).toBe(true);
  const me = (await response.json()) as { workspaces: { name: string; deployment_name?: string }[] };
  const found = me.workspaces.find((w) => w.name === workspace)?.deployment_name;
  expect(found, `deployment_name of ${workspace}`).toBeTruthy();
  return found!;
}

async function signIn(page: Page, principal: string) {
  await page.getByLabel("Principal name").fill(principal);
  await page.getByRole("button", { name: "Sign in" }).click();
}

test("the platform host has its own sign-in and session", async ({ page, context }) => {
  await page.goto(`${PLATFORM()}/`);
  await expect(page).toHaveURL(`${PLATFORM()}/platform/sign-in?next=%2Fplatform`);
  await page.getByLabel("Platform admin").fill(platformAdminPrincipal());
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page).toHaveURL(new RegExp(`^${PLATFORM()}/platform`));
  await expect(page.getByRole("heading", { name: "Accounts", level: 1 })).toBeVisible();
  const cookies = await context.cookies();
  expect(cookies.filter((c) => c.name === "lake_dev_platform").map((c) => c.domain)).toEqual([`platform.${DOMAIN}`]);
  expect(cookies.some((c) => c.name === "lake_dev_principal")).toBe(false);
});

test("an account host signs in to its own account only", async ({ page, context }) => {
  await page.goto(`${ACCOUNT(DEV_ACCOUNT)}/account`);
  await expect(page).toHaveURL(`${ACCOUNT(DEV_ACCOUNT)}/sign-in?next=%2Faccount`);
  await expect(page.getByLabel("Account")).toHaveValue(DEV_ACCOUNT);
  await expect(page.getByLabel("Account")).toHaveAttribute("readonly", "");
  await signIn(page, adminPrincipal());
  await expect(page).toHaveURL(new RegExp(`^${ACCOUNT(DEV_ACCOUNT)}/account`));
  await expect(page.getByRole("heading", { name: "Workspaces", level: 1 })).toBeVisible();
  const session = (await context.cookies()).filter((c) => c.name === "lake_dev_principal");
  expect(session.map((c) => c.domain)).toEqual([`${DEV_ACCOUNT}.admin.${DOMAIN}`]);
});

test("the account console hands the session to a workspace host with a one-time code", async ({ page, context, request }) => {
  const deployment = await deploymentName(request, WORKSPACE);
  await page.goto(`${ACCOUNT(DEV_ACCOUNT)}/sign-in`);
  await signIn(page, adminPrincipal());
  await expect(page).toHaveURL(new RegExp(`^${ACCOUNT(DEV_ACCOUNT)}/account`));

  const handoff = page.waitForRequest((r) => r.url().includes("/auth/handoff?code="));
  await page.goto(`${ACCOUNT(DEV_ACCOUNT)}/w/${WORKSPACE}/catalog`);
  const code = (await handoff).url();
  expect(new URL(code).host).toBe(`${deployment}.${DOMAIN}${PORT}`);
  await expect(page).toHaveURL(`${origin(deployment)}/w/${WORKSPACE}/catalog`);
  const domains = (await context.cookies()).filter((c) => c.name === "lake_dev_principal").map((c) => c.domain);
  expect(domains.sort()).toEqual([`${DEV_ACCOUNT}.admin.${DOMAIN}`, `${deployment}.${DOMAIN}`].sort());

  // Single use: the same code again goes to that host's sign-in.
  const other = await context.browser()!.newContext();
  const replay = await other.newPage();
  await replay.goto(code);
  await expect(replay).toHaveURL(`${origin(deployment)}/sign-in?expired=1`);
  await other.close();
});

test("a dev user from the bare domain lands on its workspace host", async ({ page, request }) => {
  const deployment = await deploymentName(request, WORKSPACE);
  await page.goto(`${base.origin}/sign-in`);
  await page.getByRole("button", { name: /analyst/ }).click();
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page).toHaveURL(new RegExp(`^${origin(deployment)}/w/${WORKSPACE}`));
});

test("a session of another account is refused on a host", async ({ page, context, request }) => {
  const deployment = await deploymentName(request, WORKSPACE);
  // acme-admin's session, planted on the dev account's hosts: never used there.
  await context.addCookies([
    { name: "lake_dev_principal", value: "acme-admin@acme", domain: `${deployment}.${DOMAIN}`, path: "/" },
    { name: "lake_dev_principal", value: "acme-admin@acme", domain: `${DEV_ACCOUNT}.admin.${DOMAIN}`, path: "/" },
  ]);
  await page.goto(`${origin(deployment)}/w/${WORKSPACE}/catalog`);
  await expect(page).toHaveURL(`${origin(deployment)}/sign-in?next=%2Fw%2F${WORKSPACE}%2Fcatalog`);
  const api = await page.request.get(`${origin(deployment)}/api/1.0/lake/me`, { headers: { "x-lake-workspace": WORKSPACE } });
  expect(api.status()).toBe(401);

  await page.goto(`${ACCOUNT(DEV_ACCOUNT)}/account/workspaces`);
  await expect(page).toHaveURL(`${ACCOUNT(DEV_ACCOUNT)}/sign-in?next=%2Faccount%2Fworkspaces`);
  await expect(page.getByText("You are signed in to account acme")).toBeVisible();

  // Signing in to this workspace host as acme's admin is refused: the workspace is not theirs.
  await page.goto(`${origin(deployment)}/sign-in`);
  await page.getByLabel("Account").fill("acme");
  await signIn(page, "acme-admin");
  await expect(page.getByRole("alert")).toContainText("PERMISSION_DENIED");
  await expect(page).toHaveURL(new RegExp(`^${origin(deployment)}/sign-in`));
});

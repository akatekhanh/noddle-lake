import { expect, type APIRequestContext, type Page, type TestInfo } from "@playwright/test";
import { METASTORE } from "./helpers";
import { followConsoleHost, onConsolePage, hostOrigin } from "./console-hosts";
import { qaToken, signInQa } from "./tenant";

// Setup and screenshots for the account, databases, settings and access
// smoke. Setup goes straight to the metastore API as the account admin, in
// the QA tenant (tenant.ts), never the dev account.

type Method = "GET" | "POST" | "PATCH";

export async function lake(request: APIRequestContext, principal: string, workspace: string | null, method: Method, path: string, data?: unknown) {
  const response = await request.fetch(`${METASTORE}/api${path}`, {
    method,
    headers: { authorization: `Bearer ${qaToken(principal, workspace)}` },
    data,
  });
  if (!response.ok()) throw new Error(`${method} ${path} failed: ${response.status()} ${await response.text()}`);
  return response.json();
}

/** A workspace with a catalog, a schema and a table filled by a SQL job (so it has a snapshot). */
export async function workspaceWithTable(request: APIRequestContext, admin: string, workspace: string, catalog: string) {
  await lake(request, admin, null, "POST", "/1.0/lake/workspaces", { name: workspace });
  await lake(request, admin, workspace, "POST", "/2.1/unity-catalog/catalogs", { name: catalog });
  await lake(request, admin, workspace, "POST", "/2.1/unity-catalog/schemas", { name: "sales", catalog_name: catalog });
  const sql = "CREATE TABLE lake.sales.orders AS SELECT * FROM (VALUES (1, 'eu'), (2, 'us'), (3, NULL)) AS t(id, region)";
  const job = await lake(request, admin, workspace, "POST", "/1.0/lake/jobs", { kind: "sql", payload: { catalog, sql } });
  await expect
    .poll(async () => (await lake(request, admin, workspace, "GET", `/1.0/lake/jobs/${job.id}`)).status, { timeout: 120_000, intervals: [1000] })
    .toBe("succeeded");
}

/** Signs in as `principal` of the QA tenant. */
export async function signIn(page: Page, principal: string) {
  await signInQa(page, principal);
}

/** A platform API call as a platform admin (`Bearer devplatform:<name>`). */
export async function platformApi(request: APIRequestContext, admin: string, method: Method, path: string, data?: unknown) {
  const response = await request.fetch(`${METASTORE}/api${path}`, { method, headers: { authorization: `Bearer devplatform:${admin}` }, data });
  if (!response.ok()) throw new Error(`${method} ${path} failed: ${response.status()} ${await response.text()}`);
  return response.json();
}

/** An account-console call as `dev:<principal>@<account>/` (phase-5 token shape). */
export async function accountApi(request: APIRequestContext, account: string, principal: string, method: Method, path: string, data?: unknown) {
  return request.fetch(`${METASTORE}/api${path}`, { method, headers: { authorization: `Bearer dev:${principal}@${account}/` }, data });
}

export async function signInPlatform(page: Page, admin: string) {
  await page.goto(`${await hostOrigin(page, "platform")}/platform/sign-in`);
  await page.getByLabel("Platform admin").fill(admin);
  await page.getByRole("button", { name: "Sign in" }).click();
  await page.waitForURL((url) => url.pathname.startsWith("/platform/") && !url.pathname.startsWith("/platform/sign-in"));
  followConsoleHost(page);
}

export async function signInToAccount(page: Page, account: string, principal: string) {
  await page.goto(`${new URL(process.env.E2E_BASE_URL ?? "http://localhost:3470").origin}/sign-in`);
  await page.getByLabel("Account", { exact: true }).fill(account);
  await page.getByLabel("Principal name").fill(principal);
  await page.getByRole("button", { name: "Sign in" }).click();
  await page.waitForURL(onConsolePage);
  followConsoleHost(page);
}

export type Area = "account" | "oltp" | "settings" | "access" | "audit" | "system" | "platform" | "quotas" | "products";

/** Screenshot named <area>-<project>-<step>.png. */
export async function areaShot(page: Page, testInfo: TestInfo, area: Area, step: string) {
  await page.screenshot({ path: `test-results/screenshots/${area}-${testInfo.project.name}-${step}.png`, fullPage: false });
}

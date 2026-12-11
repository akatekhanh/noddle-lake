import { expect, type APIRequestContext, type Page, type TestInfo } from "@playwright/test";
import { METASTORE } from "./helpers";

// Setup and screenshots for the account, databases, settings and access
// smoke. Setup goes straight to the metastore API as the account admin.

type Method = "GET" | "POST" | "PATCH";

export async function lake(request: APIRequestContext, principal: string, workspace: string | null, method: Method, path: string, data?: unknown) {
  const response = await request.fetch(`${METASTORE}/api${path}`, {
    method,
    headers: { authorization: `Bearer dev:${principal}${workspace ? `@${workspace}` : ""}` },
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

export async function signIn(page: Page, principal: string) {
  await page.goto("/sign-in");
  await page.getByLabel("Principal name").fill(principal);
  await page.getByRole("button", { name: "Sign in" }).click();
  await page.waitForURL((url) => !url.pathname.startsWith("/sign-in"));
}

export type Area = "account" | "oltp" | "settings" | "access";

/** Screenshot named <area>-<project>-<step>.png. */
export async function areaShot(page: Page, testInfo: TestInfo, area: Area, step: string) {
  await page.screenshot({ path: `test-results/screenshots/${area}-${testInfo.project.name}-${step}.png`, fullPage: false });
}

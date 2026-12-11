import type { APIRequestContext, Page, TestInfo } from "@playwright/test";
import { METASTORE } from "./helpers";

// Setup for the jobs and SQL smoke: a fresh workspace with a catalog and a
// schema, made straight through the metastore API as an account admin.
export async function api(request: APIRequestContext, principal: string, workspace: string | null, method: "POST" | "GET", path: string, data?: unknown) {
  const response = await request.fetch(`${METASTORE}/api${path}`, {
    method,
    headers: { authorization: `Bearer dev:${principal}${workspace ? `@${workspace}` : ""}` },
    data,
  });
  if (!response.ok()) throw new Error(`${method} ${path} failed: ${response.status()} ${await response.text()}`);
  return response.json();
}

export async function workspaceWithSchema(request: APIRequestContext, admin: string, workspace: string, catalog: string, schema: string) {
  await api(request, admin, null, "POST", "/1.0/lake/workspaces", { name: workspace });
  await api(request, admin, workspace, "POST", "/2.1/unity-catalog/catalogs", { name: catalog });
  await api(request, admin, workspace, "POST", "/2.1/unity-catalog/schemas", { name: schema, catalog_name: catalog });
}

export async function signIn(page: Page, principal: string) {
  await page.goto("/sign-in");
  await page.getByLabel("Principal name").fill(principal);
  await page.getByRole("button", { name: "Sign in" }).click();
  await page.waitForURL((url) => !url.pathname.startsWith("/sign-in"));
}

/** Screenshot named <area>-<project>-<step>.png (areas: jobs, sql). */
export async function areaShot(page: Page, testInfo: TestInfo, area: "jobs" | "sql", step: string) {
  await page.screenshot({ path: `test-results/screenshots/${area}-${testInfo.project.name}-${step}.png`, fullPage: false });
}

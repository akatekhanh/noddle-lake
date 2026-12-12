import { expect, type APIRequestContext, type Locator, type Page, type TestInfo } from "@playwright/test";
import { lake } from "./admin-setup";
import { METASTORE } from "./helpers";
import { qaToken } from "./tenant";

// Setup for the workload acceptance specs (compute, workflows, SQL
// warehouse, insights, OLTP daily ops): fresh, uniquely named fixtures made
// straight through the metastore API in the QA tenant (tenant.ts), and
// locators for the shared kit blocks (page header, cards) that have no ARIA
// name of their own.

/** `<project>_<base36 time>`: unique per run and per project, safe in workspace and object names. */
export function uniqueSuffix(testInfo: TestInfo): string {
  return `${testInfo.project.name}_${Date.now().toString(36)}`;
}

export async function createWorkspace(request: APIRequestContext, admin: string, workspace: string) {
  await lake(request, admin, null, "POST", "/1.0/lake/workspaces", { name: workspace });
}

/** A workspace with a catalog and schema `sales` (no tables). */
export async function workspaceWithCatalog(request: APIRequestContext, admin: string, workspace: string, catalog: string) {
  await createWorkspace(request, admin, workspace);
  await lake(request, admin, workspace, "POST", "/2.1/unity-catalog/catalogs", { name: catalog });
  await lake(request, admin, workspace, "POST", "/2.1/unity-catalog/schemas", { name: "sales", catalog_name: catalog });
}

export type ComputeKind = "job_pool" | "sql_warehouse";

/** A managed DuckDB compute (stopped), created as `admin`. */
export async function createCompute(request: APIRequestContext, admin: string, workspace: string, name: string, kind: ComputeKind) {
  return (await lake(request, admin, workspace, "POST", "/1.0/lake/computes", {
    name,
    engine: "duckdb",
    kind,
    run_mode: "managed",
    placement: "classic",
    size: "X-Small",
    max_workers: 1,
    auto_stop_minutes: 30,
  })) as { id: string; name: string };
}

export async function getJson(request: APIRequestContext, admin: string, workspace: string, path: string) {
  return lake(request, admin, workspace, "GET", path);
}

/** Starts a compute and waits until it reports running. */
export async function startCompute(request: APIRequestContext, admin: string, workspace: string, id: string) {
  await lake(request, admin, workspace, "POST", `/1.0/lake/computes/${id}/start`);
  await expect
    .poll(async () => (await getJson(request, admin, workspace, `/1.0/lake/computes/${id}`)).state, { timeout: 60_000, intervals: [500, 1000] })
    .toBe("running");
}

/** Submits a SQL job and waits until it succeeded. */
export async function runSqlJob(request: APIRequestContext, admin: string, workspace: string, catalog: string, sql: string) {
  const job = await lake(request, admin, workspace, "POST", "/1.0/lake/jobs", { kind: "sql", payload: { catalog, sql } });
  await expect
    .poll(async () => (await getJson(request, admin, workspace, `/1.0/lake/jobs/${job.id}`)).status, { timeout: 120_000, intervals: [1000] })
    .toBe("succeeded");
}

/** A database instance, waited for until AVAILABLE. */
export async function availableInstance(request: APIRequestContext, admin: string, workspace: string, name: string) {
  await lake(request, admin, workspace, "POST", "/1.0/lake/database-instances", { name });
  await expect
    .poll(async () => (await getJson(request, admin, workspace, `/1.0/lake/database-instances/${name}`)).state, { timeout: 120_000, intervals: [1000] })
    .toBe("AVAILABLE");
}

/** A call through the query gateway with a fresh data token (what the browser does). */
export async function gateway(request: APIRequestContext, admin: string, workspace: string, method: "GET" | "POST", path: string, data?: unknown) {
  const minted = await request.post(`${METASTORE}/api/1.0/lake/data-tokens`, { headers: { authorization: `Bearer ${qaToken(admin, workspace)}` }, data: {} });
  if (!minted.ok()) throw new Error(`data token failed: ${minted.status()} ${await minted.text()}`);
  const token = (await minted.json()) as { token: string; gateway_url?: string | null };
  const base = token.gateway_url || "http://127.0.0.1:8485";
  return request.fetch(`${base}/api${path}`, { method, headers: { authorization: `Bearer ${token.token}` }, data });
}

/** The page header (title, facts and actions) of the page titled `title`. */
export function pageHeader(page: Page, title: string | RegExp): Locator {
  return page.locator("header").filter({ has: page.getByRole("heading", { name: title, level: 1 }) });
}

/** A kit Card by its title. */
export function card(scope: Page | Locator, title: string): Locator {
  // The inner locator of `has` must be rooted at the page; it is matched inside each section.
  const page = "mouse" in scope ? scope : scope.page();
  return scope.locator("section").filter({ has: page.getByRole("heading", { name: title, exact: true, level: 2 }) });
}

/** Picks `option` in the kit Select named `label` inside `scope`. */
export async function choose(page: Page, scope: Page | Locator, label: string, option: string | RegExp) {
  await scope.getByRole("combobox", { name: label, exact: true }).click();
  await page.getByRole("option", { name: option }).click();
}

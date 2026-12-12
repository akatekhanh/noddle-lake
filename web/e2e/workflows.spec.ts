import { expect, test, type Page } from "@playwright/test";
import { lake, signIn } from "./admin-setup";
import { qaAdmin } from "./helpers";
import { qa, qaShot } from "./qa";
import { card, choose, getJson, pageHeader, runSqlJob, uniqueSuffix, workspaceWithCatalog } from "./qa-workloads";

// Workflows over the real dev stack: a two-task DAG made in the editor, a
// manual run watched on the run graph, and a repair of a failed run once the
// cause is fixed. Tasks are SQL jobs on the workspace's default job pool.

test.setTimeout(300_000);

type Fixture = { admin: string; suffix: string; workspace: string; catalog: string };

async function fixture(page: Page, request: Parameters<typeof workspaceWithCatalog>[0], testInfo: Parameters<typeof uniqueSuffix>[0]): Promise<Fixture> {
  const admin = qaAdmin();
  const suffix = uniqueSuffix(testInfo);
  const workspace = `wf_${suffix}`;
  const catalog = `c_${suffix}`;
  await workspaceWithCatalog(request, admin, workspace, catalog);
  await signIn(page, admin);
  return { admin, suffix, workspace, catalog };
}

/** A workflow `extract -> load` made through the API; `extract` reads `source`. */
async function twoTaskWorkflow(request: Parameters<typeof lake>[0], f: Fixture, name: string, source: string) {
  return (await lake(request, f.admin, f.workspace, "POST", "/1.0/lake/workflows", {
    name,
    tasks: [
      { key: "extract", kind: "sql", catalog: f.catalog, sql: `CREATE TABLE lake.sales.staged AS SELECT * FROM ${source}` },
      { key: "load", kind: "sql", catalog: f.catalog, depends_on: ["extract"], sql: "CREATE TABLE lake.sales.loaded AS SELECT * FROM lake.sales.staged" },
    ],
  })) as { id: string; name: string };
}

async function addTask(page: Page, key: string, catalog: string, sql: string, dependsOn?: string) {
  await page.getByRole("button", { name: "Add task" }).first().click();
  const panel = page.getByRole("dialog", { name: "New task" });
  await panel.getByLabel("Key").fill(key);
  if (dependsOn) await panel.getByRole("checkbox", { name: dependsOn }).check();
  await choose(page, panel, "Default catalog", catalog);
  await panel.getByLabel("SQL", { exact: true }).fill(sql);
  await panel.getByRole("button", { name: "Add task" }).click();
  await expect(panel).toBeHidden();
}

test("the editor creates a two-task workflow where load waits for extract", async ({ page, request }, testInfo) => {
  qa(testInfo, "workflows-create", "A workflow made in the editor saves with task load depending on task extract, drawn as a DAG");
  const f = await fixture(page, request, testInfo);
  const name = `daily_${f.suffix}`;

  await page.goto(`/w/${f.workspace}/workflows/new`);
  await expect(page.getByRole("heading", { name: "New workflow", level: 1 })).toBeVisible();
  await page.getByLabel("Name", { exact: true }).fill(name);
  await addTask(page, "extract", f.catalog, "CREATE TABLE lake.sales.staged AS SELECT 1 AS id");
  await addTask(page, "load", f.catalog, "CREATE TABLE lake.sales.loaded AS SELECT * FROM lake.sales.staged", "extract");
  const list = page.getByRole("list", { name: "Task list" });
  await expect(list.getByRole("listitem").filter({ hasText: "load" })).toContainText("After extract");
  await page.getByRole("button", { name: "Create workflow" }).click();

  await page.waitForURL(/\/workflows\/[0-9a-f-]{36}$/);
  await expect(pageHeader(page, name)).toBeVisible();
  await page.getByRole("tab", { name: "Tasks" }).click();
  const graph = card(page, "Task graph");
  await expect(graph.getByRole("button", { name: /^extract/ })).toBeVisible();
  await expect(graph.getByRole("button", { name: /^load/ })).toBeVisible();
  await qaShot(page, testInfo, "workflows-create", graph);

  // Stored as a DAG: load depends on extract.
  const id = page.url().split("/").pop()!;
  const saved = await getJson(request, f.admin, f.workspace, `/1.0/lake/workflows/${id}`);
  expect(saved.tasks.find((t: { key: string }) => t.key === "load").depends_on).toEqual(["extract"]);
});

test("Run now runs both tasks and the run graph shows them succeeded", async ({ page, request }, testInfo) => {
  qa(testInfo, "workflows-run-graph", "Run now opens the run page; its graph shows extract then load succeeded");
  const f = await fixture(page, request, testInfo);
  const workflow = await twoTaskWorkflow(request, f, `run_${f.suffix}`, "(VALUES (1), (2)) AS t(id)");

  await page.goto(`/w/${f.workspace}/workflows/${workflow.id}`);
  await pageHeader(page, workflow.name).getByRole("button", { name: "Run now" }).click();
  const dialog = page.getByRole("dialog", { name: `Run ${workflow.name} now` });
  await expect(dialog.getByText("This workflow has no parameters.")).toBeVisible();
  await dialog.getByRole("button", { name: "Run now" }).click();

  await page.waitForURL(/\/runs\/[0-9a-f-]{36}$/);
  const header = pageHeader(page, /^Run /);
  await expect(header.getByText("Succeeded", { exact: true })).toBeVisible({ timeout: 240_000 });
  const graph = card(page, "Task graph");
  await expect(graph.getByRole("button", { name: /^extract, .*Succeeded/ })).toBeVisible();
  await expect(graph.getByRole("button", { name: /^load, .*Succeeded/ })).toBeVisible();
  await qaShot(page, testInfo, "workflows-run-graph", graph);

  // A task opens its job in the slide-over.
  await graph.getByRole("button", { name: /^load/ }).click();
  await expect(page.getByRole("dialog", { name: /SQL run/ })).toBeVisible();
});

test("a failed run is repaired once its cause is fixed", async ({ page, request }, testInfo) => {
  qa(testInfo, "workflows-repair", "Repair re-runs the failed task and its downstream task as attempt 2, and the run ends Succeeded");
  const f = await fixture(page, request, testInfo);
  // extract reads a table that does not exist yet, so the first run fails.
  const workflow = await twoTaskWorkflow(request, f, `repair_${f.suffix}`, "lake.sales.raw");
  const run = await lake(request, f.admin, f.workspace, "POST", `/1.0/lake/workflows/${workflow.id}/runs`, {});
  await expect
    .poll(async () => (await getJson(request, f.admin, f.workspace, `/1.0/lake/workflows/${workflow.id}/runs/${run.run_id}`)).state, {
      timeout: 240_000,
      intervals: [1000, 2000],
    })
    .toBe("failed");

  await page.goto(`/w/${f.workspace}/workflows/${workflow.id}/runs/${run.run_id}`);
  const header = pageHeader(page, /^Run /);
  await expect(header.getByText("Failed", { exact: true })).toBeVisible();
  const graph = card(page, "Task graph");
  await expect(graph.getByRole("button", { name: /^extract, .*Failed/ })).toBeVisible();
  // Only the engine's error class reaches the control plane (never the message, which may quote values).
  await expect(page.getByRole("table", { name: "Task runs" }).getByRole("row", { name: /extract/ })).toContainText("Catalog Error");

  // Fix the cause, then repair: extract is picked, load re-runs downstream.
  await runSqlJob(request, f.admin, f.workspace, f.catalog, "CREATE TABLE lake.sales.raw AS SELECT * FROM (VALUES (1), (2)) AS t(id)");
  await header.getByRole("button", { name: "Repair run" }).click();
  const dialog = page.getByRole("dialog", { name: "Repair this run" });
  await expect(dialog.getByRole("checkbox", { name: "extract" })).toBeChecked();
  await expect(dialog.getByLabel("Downstream tasks")).toContainText("load");
  await dialog.getByRole("button", { name: /^Repair 2 tasks/ }).click();
  await expect(dialog).toBeHidden();

  await expect(header.getByText("Repair attempt 2")).toBeVisible({ timeout: 30_000 });
  await expect(header.getByText("Succeeded", { exact: true })).toBeVisible({ timeout: 240_000 });
  await expect(graph.getByRole("button", { name: /^load, .*Succeeded/ })).toBeVisible();
  await qaShot(page, testInfo, "workflows-repair", header);
});

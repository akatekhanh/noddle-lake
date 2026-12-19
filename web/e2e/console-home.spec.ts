import { expect, test, type Page } from "@playwright/test";
import { isMobile, openNav } from "./helpers";
import { qa, qaShot } from "./qa";
import { at, signInPersona, useWorkspaceHost, WORKSPACE } from "./workspace-host";

// The workspace console chrome (phase 12 restyle): the Home page, the
// command palette's object search (Cmd/Ctrl+K, architecture.yaml#web_app.access_cues
// search) and the search page, against the dev personas in workspace
// analytics. Read-only.

test.setTimeout(120_000);

test.beforeEach(async ({ request, baseURL }) => {
  await useWorkspaceHost(request, baseURL);
});

async function openPalette(page: Page) {
  // The header's "Jump to..." button; the shortcut is checked on desktop.
  await page.getByRole("button", { name: /^Search and jump to/ }).click();
  const palette = page.getByRole("dialog", { name: "Command palette" });
  await expect(palette).toBeVisible();
  return palette;
}

test("Home shows the caller's level, the start areas and recently opened objects", async ({ page }, testInfo) => {
  qa(testInfo, "home", "Workspace Home: title, Your level, Start links per area, Jump back in lists a table opened before, Your workspaces marks the current one");
  await signInPersona(page, "data-engineer");
  await page.goto(at(""));
  await expect(page.getByRole("heading", { name: WORKSPACE, level: 1 })).toBeVisible({ timeout: 30_000 });
  await expect(page.getByRole("term").filter({ hasText: "Your level" })).toBeVisible();
  const start = page.getByRole("region", { name: "Start" });
  for (const area of ["Catalog", "SQL", "Dashboards", "Settings"]) {
    await expect(start.getByRole("link", { name: new RegExp(`^${area}`) })).toBeVisible();
  }
  await expect(page.getByRole("link", { name: /Current workspace/ })).toBeVisible();

  // An opened table shows up under Jump back in (kept on this browser).
  await page.goto(at("/catalog/demo/sales/orders"));
  await expect(page.getByRole("heading", { name: "orders", level: 1 })).toBeVisible({ timeout: 60_000 });
  await openNav(page, testInfo);
  await page.getByRole("navigation", { name: "Areas" }).last().getByRole("link", { name: "Home" }).click();
  const recent = page.getByRole("heading", { name: "Jump back in", level: 2 }).locator("xpath=ancestor::section[1]");
  await expect(recent.getByRole("link", { name: /orders/ }).first()).toBeVisible({ timeout: 30_000 });
  await qaShot(page, testInfo, "home", [page.getByRole("heading", { name: WORKSPACE, level: 1 }), start]);
});

test("the command palette finds objects as the caller, with the browse-only lock", async ({ page }, testInfo) => {
  qa(testInfo, "palette", "Cmd/Ctrl+K palette: typing orders lists demo.sales.orders under Objects (with the lock badge for viewer); Enter opens the table");
  await signInPersona(page, "viewer");
  await page.goto(at(""));
  await expect(page.getByRole("heading", { name: WORKSPACE, level: 1 })).toBeVisible({ timeout: 30_000 });
  let palette;
  if (isMobile(testInfo)) palette = await openPalette(page);
  else {
    await page.keyboard.press("ControlOrMeta+k");
    palette = page.getByRole("dialog", { name: "Command palette" });
    await expect(palette).toBeVisible();
  }
  await palette.getByRole("combobox", { name: "Search objects, pages and actions" }).fill("orders");
  const objects = palette.getByRole("group", { name: "Objects" });
  const hit = objects.getByRole("option", { name: /^demo\.sales\.orders Table/ });
  await expect(hit).toBeVisible({ timeout: 30_000 });
  await expect(hit.locator("[data-object-lock]")).toBeAttached();
  await expect(objects.getByRole("option", { name: 'See all results for "orders"' })).toBeVisible();
  await qaShot(page, testInfo, "palette", palette);
  await hit.click();
  await expect(page).toHaveURL(/\/catalog\/demo\/sales\/orders/);
  await expect(page.getByRole("heading", { name: "orders", level: 1 })).toBeVisible({ timeout: 60_000 });
});

test("See all results opens the search page with type facets", async ({ page }, testInfo) => {
  qa(testInfo, "search", "Search page: the query from the palette, a Tables facet with its count, demo.sales.orders linking to its page");
  await signInPersona(page, "data-engineer");
  await page.goto(at(""));
  const palette = await openPalette(page);
  await palette.getByRole("combobox", { name: "Search objects, pages and actions" }).fill("orders");
  await palette.getByRole("option", { name: 'See all results for "orders"' }).click();
  await expect(page).toHaveURL(/\/search\?q=orders/);
  await expect(page.getByRole("heading", { name: "Search", level: 1 })).toBeVisible();
  await expect(page.getByRole("searchbox", { name: "Search objects" })).toHaveValue("orders");
  await expect(page.getByRole("group", { name: "Object types" }).getByRole("button", { name: /^Tables \d+/ })).toBeVisible({ timeout: 30_000 });
  const results = page.getByRole("table", { name: "Search results" });
  const link = results.getByRole("link", { name: "demo.sales.orders" });
  // On a phone the table may render as a list; the link is there either way.
  await expect(page.getByRole("link", { name: "demo.sales.orders" }).first()).toBeVisible();
  await qaShot(page, testInfo, "search", [page.getByRole("heading", { name: "Search", level: 1 }), page.getByRole("link", { name: "demo.sales.orders" }).first()]);
  if (await link.count()) await expect(link).toHaveAttribute("href", /\/catalog\/demo\/sales\/orders$/);
});

test("search never shows what the caller may not browse", async ({ page }, testInfo) => {
  qa(testInfo, "search-trimmed", "ws-admin (no catalog grants): searching orders finds nothing");
  await signInPersona(page, "ws-admin");
  await page.goto(at("/search?q=orders"));
  await expect(page.getByRole("heading", { name: "Search", level: 1 })).toBeVisible({ timeout: 30_000 });
  await expect(page.getByRole("searchbox", { name: "Search objects" })).toHaveValue("orders");
  await expect(page.getByText(/^No (objects|results|matches)/).first()).toBeVisible({ timeout: 30_000 });
  await expect(page.getByRole("link", { name: "demo.sales.orders" })).toHaveCount(0);
  await qaShot(page, testInfo, "search-trimmed", page.getByRole("main"));
});

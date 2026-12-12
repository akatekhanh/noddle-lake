import { expect, test } from "@playwright/test";
import { qaAdmin } from "./helpers";
import { signIn } from "./admin-setup";
import { qa, qaShot } from "./qa";

// Phase-10 AI areas over the real dev stack: model serving, the AI gateway
// overview, vector search, feature tables and the playground. The phase-10
// operations are planned in the contract and not served yet, so the spec
// runs only with E2E_PHASE10=1 once the backend and the AI gateway land.
test.skip(!process.env.E2E_PHASE10, "phase-10 operations are not served yet (set E2E_PHASE10=1 once they are)");

test("every AI area opens under the AI product", async ({ page }, testInfo) => {
  qa(testInfo, "ai-areas", "every AI area opens under the AI product");
  await signIn(page, qaAdmin());
  for (const [path, heading] of [
    ["models", "Models"],
    ["serving", "Model serving"],
    ["ai-gateway", "AI gateway"],
    ["vector-search", "Vector search"],
    ["features", "Feature tables"],
    ["playground", "Playground"],
  ] as const) {
    await page.goto(`/w/default/${path}`);
    await expect(page.getByRole("heading", { name: heading, level: 1 })).toBeVisible();
  }
  await qaShot(page, testInfo, "ai-areas", page.getByRole("heading", { name: "Playground", level: 1 }));
});

test("creates a vector search endpoint", async ({ page }, testInfo) => {
  qa(testInfo, "ai-vector-search-create", "a vector search endpoint is created and listed");
  const name = `vs-${Date.now().toString(36)}`;
  await signIn(page, qaAdmin());
  await page.goto("/w/default/vector-search");
  await page.getByRole("button", { name: "Create endpoint" }).first().click();
  const dialog = page.getByRole("dialog", { name: "Create vector search endpoint" });
  await dialog.getByLabel("Name").fill(name);
  await dialog.getByRole("button", { name: "Create" }).click();
  await expect(page.getByRole("table", { name: "Vector search endpoints" }).getByText(name)).toBeVisible();
  await qaShot(page, testInfo, "ai-vector-search-create", page.getByRole("table", { name: "Vector search endpoints" }).getByRole("row", { name: new RegExp(name) }));
});

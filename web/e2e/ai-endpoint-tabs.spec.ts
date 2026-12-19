import { expect, test } from "@playwright/test";
import { qaAdmin } from "./helpers";
import { signIn } from "./admin-setup";
import { qa, qaShot } from "./qa";
import { ai, endpointReady, freshWorkspace, pick, providerConnection, stamp, UNREACHABLE_BASE_URL } from "./qa-ai";

// The serving endpoint's gateway tabs (phase 13) over the real dev stack, in
// a fresh QA-tenant workspace: Rate limits & guardrails (a per-caller limit)
// and Traffic & fallback (a fallback entity), both checked in the stored
// config; Inference table (location pickers, the CREATE TABLE note) and
// Traces (off until the inference table is on). No provider is called.

test.setTimeout(180_000);

test("endpoint tabs edit rate limits and fallback, and explain inference tables and traces", async ({ page, request }, testInfo) => {
  qa(testInfo, "ai-endpoint-tabs", "Endpoint page: per-caller limit of 30 calls a minute saved, fallback entity saved, inference table location pickers, traces off with a link to Inference table");
  const s = stamp(testInfo);
  const ws = await freshWorkspace(request, `aet_${s}`);
  const connection = `aet_${s}`;
  const name = `aet_${s}`;
  await providerConnection(request, ws, connection, UNREACHABLE_BASE_URL);
  const model = (provider_model: string) => ({ connection, provider_model, task: "chat" });
  await ai(request, ws, "POST", "/1.0/lake/serving-endpoints", {
    name,
    served_entities: [
      { name: "primary", entity_name: connection, external_model: model("fake-chat") },
      { name: "backup", entity_name: connection, external_model: model("fake-chat-2") },
    ],
    traffic: [
      { served_entity: "primary", percentage: 100 },
      { served_entity: "backup", percentage: 0 },
    ],
  });
  await endpointReady(request, ws, name);
  const stored = async () => (await ai(request, ws, "GET", `/1.0/lake/serving-endpoints/${name}`)).config;

  await signIn(page, qaAdmin());
  await page.goto(`/w/${ws}/serving/${name}`);
  await expect(page.getByRole("heading", { name, level: 1 })).toBeVisible({ timeout: 30_000 });
  const sections = page.getByRole("tablist", { name: "Endpoint sections" });
  for (const tab of ["Overview", "Usage", "Traffic & fallback", "Rate limits & guardrails", "Inference table", "Traces", "Query", "Permissions"]) {
    await expect(sections.getByRole("tab", { name: new RegExp(`^${tab}`) })).toBeVisible();
  }

  // Rate limits: one per-caller limit, saved.
  await sections.getByRole("tab", { name: /^Rate limits/ }).click();
  const gateway = page.getByRole("form", { name: "Gateway settings" });
  await gateway.getByRole("button", { name: "Add limit" }).click();
  await gateway.getByRole("textbox", { name: "Limit 1 calls a minute" }).fill("30");
  await gateway.getByRole("button", { name: "Save gateway settings" }).click();
  await expect.poll(async () => (await stored()).rate_limits ?? [], { timeout: 30_000 }).toEqual([expect.objectContaining({ key: "principal", calls: 30 })]);
  await expect(sections.getByRole("tab", { name: /^Rate limits & guardrails 1/ })).toBeVisible();
  await qaShot(page, testInfo, "ai-endpoint-limits", gateway);

  // Traffic & fallback: the split adds up to 100%; a fallback entity can be added.
  await sections.getByRole("tab", { name: /^Traffic/ }).click();
  const traffic = page.getByRole("form", { name: "Traffic and fallback" });
  await expect(traffic.getByText(/^Total 100%/)).toBeVisible();
  await pick(page, traffic.getByRole("combobox", { name: "Fallback entity to add" }), /^backup/);
  await traffic.getByRole("button", { name: "Add to fallback" }).click();
  await expect(traffic.getByRole("heading", { name: /^Fallback 1/ })).toBeVisible();
  await traffic.getByRole("button", { name: "Save traffic" }).click();
  await expect.poll(async () => (await stored()).fallback ?? [], { timeout: 30_000 }).toEqual(["backup"]);
  await qaShot(page, testInfo, "ai-endpoint-traffic", traffic);

  // Inference table: a location is picked catalog first, and enabling needs CREATE TABLE.
  await sections.getByRole("tab", { name: "Inference table" }).click();
  const inference = page.getByRole("form", { name: "Inference table" });
  await expect(inference.getByRole("combobox", { name: "Location schema" })).toBeDisabled();
  await expect(inference.getByText("Enabling needs CREATE TABLE on this schema", { exact: false })).toBeVisible();
  await expect(inference.getByRole("textbox", { name: "Table prefix" })).toHaveValue(name);
  await qaShot(page, testInfo, "ai-endpoint-inference", inference);

  // Traces: off until the inference table is on; the empty state points there.
  await sections.getByRole("tab", { name: "Traces" }).click();
  await expect(page.getByText("Traces are off for this endpoint")).toBeVisible();
  await page.getByRole("button", { name: "Open Inference table" }).click();
  await expect(sections.getByRole("tab", { name: "Inference table" })).toHaveAttribute("aria-selected", "true");
});

import { expect as baseExpect, test } from "@playwright/test";
import { qaAdmin } from "./helpers";
import { signIn } from "./admin-setup";
import { qa, qaShot } from "./qa";
import {
  ai,
  card,
  endpointReady,
  externalEndpoint,
  FAKE_KEY,
  fakeAnswer,
  freshWorkspace,
  pick,
  providerConnection,
  stamp,
  startFakeProvider,
  UNREACHABLE_BASE_URL,
} from "./qa-ai";

// next dev compiles a route on its first visit; give first paints room.
const expect = baseExpect.configure({ timeout: 15_000 });

// Model serving over the real dev stack (phase 10, ADR-026): an
// OPENAI_COMPATIBLE connection holds the provider key (stored in the data
// plane), a serving endpoint serves an external model behind it, and the
// endpoint's Query tab calls the AI gateway from the browser. No real
// provider: an unreachable base URL, a connection without a key, and a fake
// OpenAI-compatible server on loopback (the AI gateway runs natively on the
// same host, so it reaches 127.0.0.1).

test("creates a serving endpoint for an external model behind a provider connection", async ({ page, request }, testInfo) => {
  qa(testInfo, "ai-serving-create", "Create serving endpoint slide-over serves an external model through an OPENAI_COMPATIBLE connection");
  const s = stamp(testInfo);
  const ws = await freshWorkspace(request, `ais_${s}`);
  const connection = `prov_${s}`;
  const name = `chat_${s}`;
  await providerConnection(request, ws, connection, UNREACHABLE_BASE_URL);

  await signIn(page, qaAdmin());
  await page.goto(`/w/${ws}/serving`);
  await expect(page.getByRole("heading", { name: "Model serving", level: 1 })).toBeVisible();
  await expect(page.getByText("No serving endpoints")).toBeVisible();
  await page.getByRole("button", { name: "Create endpoint" }).first().click();

  const editor = page.getByRole("dialog", { name: "Create serving endpoint" });
  await editor.getByRole("button", { name: "Create", exact: true }).click();
  await expect(editor.getByLabel("Name")).toHaveAttribute("aria-invalid", "true");

  await editor.getByLabel("Name").fill(name);
  await pick(page, editor.getByRole("combobox", { name: "Served entity 1 serves" }), "External model (provider connection)");
  // Needs listConnections; see the BACKEND note in product-switcher.spec.ts (500 with many connections).
  await pick(page, editor.getByRole("combobox", { name: "Served entity 1 connection" }), `${connection} (${UNREACHABLE_BASE_URL})`);
  await editor.getByRole("textbox", { name: "Served entity 1 provider model" }).fill("gpt-fake");
  await pick(page, editor.getByRole("combobox", { name: "Served entity 1 task" }), "Chat");
  await expect(editor.getByText("Traffic total 100%")).toBeVisible();
  await editor.getByRole("button", { name: "Create", exact: true }).click();

  await expect(page).toHaveURL(new RegExp(`/w/${ws}/serving/${name}$`));
  await expect(page.getByRole("heading", { name, level: 1 })).toBeVisible();
  const entities = page.getByRole("table", { name: "Served entities" });
  await expect(entities).toContainText(connection);
  await expect(entities).toContainText("external");
  await expect(entities).toContainText("100%");

  // The request shape the editor sent, as the server stored it.
  const stored = await ai(request, ws, "GET", `/1.0/lake/serving-endpoints/${name}`);
  expect(stored.config.served_entities[0].external_model).toEqual({ connection, provider_model: "gpt-fake", task: "chat" });
  expect(stored.creator).toBe(qaAdmin());
  await qaShot(page, testInfo, "ai-serving-create", entities);
});

test("a provider that cannot be reached shows an inline error on the Query tab", async ({ page, request }, testInfo) => {
  qa(testInfo, "ai-serving-unreachable", "Query tab shows an inline error, and no answer, when the provider base URL is unreachable");
  const s = stamp(testInfo);
  const ws = await freshWorkspace(request, `aiu_${s}`);
  const name = `down_${s}`;
  await providerConnection(request, ws, `down_${s}`, UNREACHABLE_BASE_URL);
  await externalEndpoint(request, ws, name, `down_${s}`);
  await endpointReady(request, ws, name);

  await signIn(page, qaAdmin());
  await page.goto(`/w/${ws}/serving/${name}?tab=query`);
  const input = page.getByLabel("Input");
  await expect(input).toBeVisible();
  await expect(page.getByRole("button", { name: "Send" })).toBeDisabled();
  await input.fill("hello");
  await page.getByRole("button", { name: "Send" }).click();

  // The AI gateway answers 503 TEMPORARILY_UNAVAILABLE with a fixed message (no upstream detail).
  const alert = page.getByRole("alert").filter({ hasText: "Temporarily unavailable" });
  await expect(alert).toBeVisible({ timeout: 30_000 });
  await expect(page.getByRole("button", { name: "Send" })).toBeEnabled();
  await expect(page.getByLabel("Response body")).toHaveCount(0);
  await qaShot(page, testInfo, "ai-serving-unreachable", alert);
});

test("a connection without a stored key is refused with FAILED_PRECONDITION", async ({ page, request }, testInfo) => {
  qa(testInfo, "ai-serving-no-key", "Query tab explains that the data plane holds no provider key for the connection");
  const s = stamp(testInfo);
  const ws = await freshWorkspace(request, `aik_${s}`);
  const connection = `nokey_${s}`;
  const name = `nokey_${s}`;
  await providerConnection(request, ws, connection, UNREACHABLE_BASE_URL, false);
  await externalEndpoint(request, ws, name, connection);
  await endpointReady(request, ws, name);

  await signIn(page, qaAdmin());
  await page.goto(`/w/${ws}/serving/${name}?tab=query`);
  await page.getByLabel("Input").fill("hello");
  await page.getByRole("button", { name: "Send" }).click();
  const alert = page.getByRole("alert").filter({ hasText: "Not possible right now" });
  await expect(alert).toContainText(`holds no provider key for connection ${connection}`);
  // The UI strips the code prefix the server repeats in the message.
  await expect(alert).not.toContainText("FAILED_PRECONDITION:");
  await qaShot(page, testInfo, "ai-serving-no-key", alert);
});

test("a fake OpenAI-compatible provider answers on the Query tab", async ({ page, request }, testInfo) => {
  qa(testInfo, "ai-serving-fake-query", "Query tab sends a chat request through the AI gateway and renders the provider's answer and body");
  const provider = await startFakeProvider();
  try {
    const s = stamp(testInfo);
    const ws = await freshWorkspace(request, `aif_${s}`);
    const name = `fake_${s}`;
    await providerConnection(request, ws, `fake_${s}`, provider.baseUrl);
    await externalEndpoint(request, ws, name, `fake_${s}`);
    await endpointReady(request, ws, name);

    await signIn(page, qaAdmin());
    await page.goto(`/w/${ws}/serving/${name}?tab=query`);
    await expect(page.getByText(/Sent to http:\/\/localhost:8487/)).toBeVisible();
    await page.getByLabel("Input").fill("hello from e2e");
    await page.getByRole("button", { name: "Send" }).click();

    const answer = card(page, "Answer");
    await expect(page.getByText(fakeAnswer("hello from e2e"), { exact: true })).toBeVisible({ timeout: 30_000 });
    await expect(page.getByLabel("Response body")).toContainText("chatcmpl-fake");
    await expect(page.getByLabel("Response body")).not.toContainText(FAKE_KEY);

    // The gateway called the provider with the stored key and the entity's provider model.
    const call = provider.calls.find((c) => c.path === "/v1/chat/completions");
    expect(call?.authorization).toBe(`Bearer ${FAKE_KEY}`);
    expect(call?.body.model).toBe("fake-chat");
    await qaShot(page, testInfo, "ai-serving-fake-query", answer);
  } finally {
    await provider.close();
  }
});

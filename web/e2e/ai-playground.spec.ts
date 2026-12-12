import { expect as baseExpect, test, type Page } from "@playwright/test";
import { qaAdmin } from "./helpers";
import { signIn } from "./admin-setup";
import { qa, qaShot } from "./qa";
import { card, endpointReady, externalEndpoint, fakeAnswer, freshWorkspace, pick, providerConnection, stamp, startFakeProvider, UNREACHABLE_BASE_URL } from "./qa-ai";

// The AI playground over the real dev stack (phase 10): the empty state
// when no chat endpoint can be queried, picking an endpoint, a streamed
// answer from a fake OpenAI-compatible provider on loopback, the loading
// state with Stop, settings validation, and the inline error of an
// unreachable provider. Conversations stay in the page.

// next dev compiles a route on its first visit; give first paints room.
const expect = baseExpect.configure({ timeout: 15_000 });

function conversation(page: Page) {
  return card(page, "Conversation");
}

async function send(page: Page, text: string) {
  await page.getByLabel("Message").fill(text);
  await page.getByRole("button", { name: "Send" }).click();
}

test("the playground is empty without a chat endpoint the user can query", async ({ page, request }, testInfo) => {
  qa(testInfo, "ai-playground-empty", "Playground shows its empty state when the workspace has only a non-chat (embeddings) endpoint");
  const s = stamp(testInfo);
  const ws = await freshWorkspace(request, `pge_${s}`);
  // An embeddings endpoint does not count: the playground needs a chat task.
  await providerConnection(request, ws, `emb_${s}`, UNREACHABLE_BASE_URL);
  await externalEndpoint(request, ws, `emb_${s}`, `emb_${s}`, "embeddings");

  await signIn(page, qaAdmin());
  await page.goto(`/w/${ws}/playground`);
  await expect(page.getByRole("heading", { name: "Playground", level: 1 })).toBeVisible();
  const empty = page.getByText("No endpoint to chat with");
  await expect(empty).toBeVisible();
  await expect(page.getByLabel("Message")).toHaveCount(0);
  await qaShot(page, testInfo, "ai-playground-empty", page.locator("section").filter({ has: empty }));
});

test("chats with a picked endpoint and streams the answer", async ({ page, request }, testInfo) => {
  qa(testInfo, "ai-playground-chat", "Picking the second chat endpoint and sending a prompt streams the fake provider's answer with token usage");
  const provider = await startFakeProvider();
  try {
    const s = stamp(testInfo);
    const ws = await freshWorkspace(request, `pgc_${s}`);
    await providerConnection(request, ws, `fake_${s}`, provider.baseUrl);
    await externalEndpoint(request, ws, `a_${s}`, `fake_${s}`);
    await externalEndpoint(request, ws, `b_${s}`, `fake_${s}`);
    await endpointReady(request, ws, `b_${s}`);

    await signIn(page, qaAdmin());
    await page.goto(`/w/${ws}/playground`);
    const endpoint = page.getByRole("combobox", { name: "Endpoint" });
    await expect(endpoint).toContainText(`a_${s}`);
    await pick(page, endpoint, `b_${s}`);
    await expect(endpoint).toContainText(`b_${s}`);
    await expect(page.getByText("No messages yet.")).toBeVisible();
    await expect(page.getByRole("button", { name: "Send" })).toBeDisabled();

    // Settings are checked before anything is sent.
    await page.getByLabel("Temperature").fill("3");
    await expect(page.getByText("From 0 to 2.")).toBeVisible();
    await page.getByLabel("Message").fill("hello");
    await expect(page.getByRole("button", { name: "Send" })).toBeDisabled();
    await page.getByLabel("Temperature").fill("0.2");
    await page.getByLabel("System prompt").fill("Answer briefly.");

    await send(page, "hello playground");
    const transcript = page.getByRole("list", { name: "Conversation" });
    await expect(transcript.getByRole("listitem", { name: "You" })).toHaveText("hello playground");
    const answer = transcript.getByRole("listitem", { name: "Assistant" });
    await expect(answer).toContainText(fakeAnswer("hello playground"), { timeout: 30_000 });
    await expect(answer).toContainText("7 tokens in, 5 out");

    const call = provider.calls.find((c) => c.path === "/v1/chat/completions");
    expect(call?.body.stream).toBe(true);
    expect(call?.body.temperature).toBe(0.2);
    expect(call?.body.messages).toEqual([
      { role: "system", content: "Answer briefly." },
      { role: "user", content: "hello playground" },
    ]);
    await qaShot(page, testInfo, "ai-playground-chat", conversation(page));

    await page.getByRole("button", { name: "Clear" }).click();
    await expect(page.getByText("No messages yet.")).toBeVisible();
  } finally {
    await provider.close();
  }
});

test("shows the loading state while an answer streams, and Stop ends it", async ({ page, request }, testInfo) => {
  qa(testInfo, "ai-playground-loading", "While the answer streams the turn shows a placeholder and a Stop button; Stop ends the stream");
  const provider = await startFakeProvider();
  try {
    const s = stamp(testInfo);
    const ws = await freshWorkspace(request, `pgl_${s}`);
    await providerConnection(request, ws, `fake_${s}`, provider.baseUrl);
    await externalEndpoint(request, ws, `slow_${s}`, `fake_${s}`);
    await endpointReady(request, ws, `slow_${s}`);

    await signIn(page, qaAdmin());
    await page.goto(`/w/${ws}/playground`);
    await send(page, "slow question");
    const stop = page.getByRole("button", { name: "Stop" });
    await expect(stop).toBeVisible();
    const answer = page.getByRole("list", { name: "Conversation" }).getByRole("listitem", { name: "Assistant" });
    await expect(answer).toContainText("...");
    await expect(page.getByRole("button", { name: "Send" })).toBeDisabled();
    await qaShot(page, testInfo, "ai-playground-loading", conversation(page));

    await stop.click();
    await expect(stop).toBeHidden();
    await expect(answer.getByRole("alert")).toHaveCount(0);
    await expect(answer).toHaveText("Stopped.");
    await page.getByLabel("Message").fill("next");
    await expect(page.getByRole("button", { name: "Send" })).toBeEnabled();
  } finally {
    await provider.close();
  }
});

test("an unreachable provider shows an inline error on the answer", async ({ page, request }, testInfo) => {
  qa(testInfo, "ai-playground-error", "A chat with an unreachable provider ends the turn with an inline error and lets the user send again");
  const s = stamp(testInfo);
  const ws = await freshWorkspace(request, `pgx_${s}`);
  await providerConnection(request, ws, `down_${s}`, UNREACHABLE_BASE_URL);
  await externalEndpoint(request, ws, `down_${s}`, `down_${s}`);
  await endpointReady(request, ws, `down_${s}`);

  await signIn(page, qaAdmin());
  await page.goto(`/w/${ws}/playground`);
  await send(page, "anyone there?");
  const answer = page.getByRole("list", { name: "Conversation" }).getByRole("listitem", { name: "Assistant" });
  const alert = answer.getByRole("alert");
  // The AI gateway answers 503 TEMPORARILY_UNAVAILABLE with a fixed message (no upstream detail).
  await expect(alert).toContainText("Temporarily unavailable", { timeout: 30_000 });
  await expect(page.getByRole("button", { name: "Stop" })).toBeHidden();
  // Only the error: no empty answer bubble above it.
  await expect(answer.locator(":scope > *")).toHaveCount(1);
  await page.getByLabel("Message").fill("retry");
  await expect(page.getByRole("button", { name: "Send" })).toBeEnabled();
  await qaShot(page, testInfo, "ai-playground-error", conversation(page));
});

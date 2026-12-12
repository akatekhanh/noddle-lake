import { createServer, type IncomingMessage, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { expect, type APIRequestContext, type Locator, type Page, type TestInfo } from "@playwright/test";
import { METASTORE } from "./helpers";
import { qaAdmin, qaToken } from "./tenant";

// Fixtures for the AI area specs (phase 10, ADR-026): a fresh workspace per
// test, provider connections whose key is stored in the data plane, serving
// endpoints through the metastore API, and a fake OpenAI-compatible provider
// on loopback. The AI gateway runs natively next to the test runner, so it
// reaches 127.0.0.1 directly.

/** A provider base URL nothing listens on (TCP discard port). */
export const UNREACHABLE_BASE_URL = "http://127.0.0.1:9/v1";

/** The fake api_key stored for every test connection. */
export const FAKE_KEY = "sk-e2e-fake-key";

type Method = "GET" | "POST" | "PUT" | "PATCH" | "DELETE";

/** Unique, name-rule-safe suffix: project + base-36 time. */
export function stamp(testInfo: TestInfo): string {
  return `${testInfo.project.name}_${Date.now().toString(36)}`;
}

/** A metastore call as the QA tenant's admin in `workspace` (null: its default workspace). */
export async function ai(request: APIRequestContext, workspace: string | null, method: Method, path: string, data?: unknown) {
  const response = await request.fetch(`${METASTORE}/api${path}`, {
    method,
    headers: { authorization: `Bearer ${qaToken(qaAdmin(), workspace)}` },
    data,
  });
  if (!response.ok()) throw new Error(`${method} ${path} failed: ${response.status()} ${await response.text()}`);
  const text = await response.text();
  return text ? JSON.parse(text) : {};
}

/** A new workspace in the QA tenant (both products enabled), named `name`. */
export async function freshWorkspace(request: APIRequestContext, name: string): Promise<string> {
  await ai(request, null, "POST", "/1.0/lake/workspaces", { name });
  return name;
}

type DataToken = { token: string; gateway_url: string; ai_gateway_url: string | null };

export async function dataToken(request: APIRequestContext, workspace: string): Promise<DataToken> {
  return ai(request, workspace, "POST", "/1.0/lake/data-tokens", {});
}

/**
 * An OPENAI_COMPATIBLE connection at `baseUrl`; with `withKey`, its api_key
 * is stored in the data plane through the query gateway (putConnectionSecrets).
 */
export async function providerConnection(request: APIRequestContext, workspace: string, name: string, baseUrl: string, withKey = true) {
  await ai(request, workspace, "POST", "/2.1/unity-catalog/connections", { name, connection_type: "OPENAI_COMPATIBLE", options: { base_url: baseUrl } });
  if (!withKey) return;
  const token = await dataToken(request, workspace);
  const response = await request.put(`${token.gateway_url}/api/1.0/lake/connections/${name}/secret-options`, {
    headers: { authorization: `Bearer ${token.token}` },
    data: { options: { api_key: FAKE_KEY } },
  });
  if (!response.ok()) throw new Error(`putConnectionSecrets ${name} failed: ${response.status()} ${await response.text()}`);
}

/** A serving endpoint with one external model behind `connection`. */
export async function externalEndpoint(
  request: APIRequestContext,
  workspace: string,
  name: string,
  connection: string,
  task: "chat" | "completions" | "embeddings" = "chat",
) {
  return ai(request, workspace, "POST", "/1.0/lake/serving-endpoints", {
    name,
    served_entities: [{ name: "primary", entity_name: connection, external_model: { connection, provider_model: `fake-${task}`, task } }],
  });
}

/** Picks `option` in the kit Select (Radix) whose trigger is `trigger`. */
export async function pick(page: Page, trigger: Locator, option: string | RegExp) {
  await trigger.click();
  await page.getByRole("option", typeof option === "string" ? { name: option, exact: true } : { name: option }).click();
}

// Fake OpenAI-compatible provider ---------------------------------------------------

export type ProviderCall = { path: string; authorization: string | undefined; body: Record<string, unknown> };

export type FakeProvider = {
  baseUrl: string;
  calls: ProviderCall[];
  close: () => Promise<void>;
};

async function readBody(req: IncomingMessage): Promise<Record<string, unknown>> {
  const chunks: Buffer[] = [];
  for await (const chunk of req) chunks.push(chunk as Buffer);
  try {
    return JSON.parse(Buffer.concat(chunks).toString("utf8") || "{}") as Record<string, unknown>;
  } catch {
    return {};
  }
}

const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/** The deterministic answer of the fake chat model. */
export function fakeAnswer(prompt: string): string {
  return `fake answer: ${prompt}`;
}

function lastUserText(body: Record<string, unknown>): string {
  const messages = (body.messages as { role: string; content: string }[] | undefined) ?? [];
  return [...messages].reverse().find((m) => m.role === "user")?.content ?? String(body.prompt ?? "");
}

/**
 * Starts a fake provider on 127.0.0.1:<free port> answering /v1/models,
 * /v1/chat/completions (streamed when asked; a prompt containing "slow"
 * waits 4 s before each piece), /v1/completions and /v1/embeddings (4-dim).
 */
export async function startFakeProvider(): Promise<FakeProvider> {
  const calls: ProviderCall[] = [];
  const server: Server = createServer(async (req, res) => {
    const path = (req.url ?? "").split("?")[0] ?? "";
    const body = req.method === "POST" ? await readBody(req) : {};
    calls.push({ path, authorization: req.headers.authorization, body });
    const json = (status: number, data: unknown) => {
      res.writeHead(status, { "content-type": "application/json" });
      res.end(JSON.stringify(data));
    };
    const usage = { prompt_tokens: 7, completion_tokens: 5, total_tokens: 12 };
    if (path === "/v1/models") return json(200, { object: "list", data: [{ id: "fake-chat", object: "model" }] });
    if (path === "/v1/embeddings") {
      const inputs = Array.isArray(body.input) ? body.input : [body.input];
      return json(200, { object: "list", data: inputs.map((_, index) => ({ object: "embedding", index, embedding: [0.1, 0.2, 0.3, 0.4] })), usage });
    }
    if (path === "/v1/completions") return json(200, { choices: [{ index: 0, text: fakeAnswer(String(body.prompt ?? "")) }], usage });
    if (path !== "/v1/chat/completions") return json(404, { error: { message: `no route ${path}` } });
    const prompt = lastUserText(body);
    const answer = fakeAnswer(prompt);
    const slow = prompt.includes("slow");
    if (!body.stream) {
      if (slow) await wait(4000);
      return json(200, { id: "chatcmpl-fake", object: "chat.completion", choices: [{ index: 0, message: { role: "assistant", content: answer }, finish_reason: "stop" }], usage });
    }
    res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-cache" });
    const pieces = answer.match(/.{1,6}/g) ?? [answer];
    for (const piece of pieces) {
      if (slow) await wait(4000);
      if (res.destroyed) return;
      res.write(`data: ${JSON.stringify({ choices: [{ index: 0, delta: { content: piece } }] })}\n\n`);
    }
    res.write(`data: ${JSON.stringify({ choices: [{ index: 0, delta: {}, finish_reason: "stop" }], usage })}\n\n`);
    res.end("data: [DONE]\n\n");
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address() as AddressInfo;
  return {
    baseUrl: `http://127.0.0.1:${port}/v1`,
    calls,
    close: () =>
      new Promise((resolve) => {
        server.closeAllConnections();
        server.close(() => resolve());
      }),
  };
}

/** Waits until the endpoint reports READY (external models are ready at once). */
export async function endpointReady(request: APIRequestContext, workspace: string, name: string) {
  await expect.poll(async () => (await ai(request, workspace, "GET", `/1.0/lake/serving-endpoints/${name}`)).state, { timeout: 30_000 }).toBe("READY");
}

/** The kit Card (an unlabelled <section>) whose heading is `title`. */
export function card(page: Page, title: string): Locator {
  return page.locator("section").filter({ has: page.getByRole("heading", { name: title, exact: true, level: 2 }) });
}

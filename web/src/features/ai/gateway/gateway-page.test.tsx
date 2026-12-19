import { screen, waitFor, within } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import { ai, seedServingEndpoint } from "@/test/msw/fake-ai";
import { ucObjects } from "@/test/msw/fake-uc-objects";
import { server } from "@/test/msw/server";
import { renderWithProviders } from "@/test/render";
import { GatewayPage } from "./gateway-page";
import { sdkSnippet, TOKEN_PLACEHOLDER } from "./sdk-snippet";

describe("GatewayPage", () => {
  it("summarises every endpoint's limits, guardrails and 24-hour usage, linking to its Gateway tab", async () => {
    seedServingEndpoint("support-bot", {}, {
      rate_limits: [{ key: "principal", calls: 30, renewal_period: "minute" }],
      payload_logging: true,
      guardrails: { blocked_keywords: ["salary"], pii: "mask" },
    });
    seedServingEndpoint("plain");
    ai.current.usage["support-bot"] = [{ start: 1, requests: 40, input_tokens: 300, output_tokens: 100, errors: 2 }];
    ucObjects.current.connections.push({ name: "openai-prod", connection_type: "OPENAI_COMPATIBLE", options: { base_url: "https://api.example.test/v1" }, owner: "ann" });
    ucObjects.current.connections.push({ name: "pg", connection_type: "POSTGRESQL", options: { host: "db" }, owner: "ann" });
    renderWithProviders(<GatewayPage />, { url: "/w/default/ai-gateway" });

    const table = await screen.findByRole("table", { name: "Gateway settings by endpoint" });
    const bot = await within(table).findByRole("row", { name: /support-bot/ });
    expect(within(bot).getByRole("link", { name: "Gateway settings of support-bot" })).toHaveAttribute("href", "/w/default/serving/support-bot?tab=gateway");
    expect(within(bot).getByText("30 calls a minute per caller")).toBeInTheDocument();
    expect(within(bot).getByText("1 blocked keyword")).toBeInTheDocument();
    expect(within(bot).getByText("PII masked")).toBeInTheDocument();
    expect(within(bot).getByText("payload logging")).toBeInTheDocument();
    expect(await within(bot).findByText("40")).toBeInTheDocument();
    expect(within(table).getByRole("row", { name: /plain/ })).toHaveTextContent("None");

    const connections = await screen.findByRole("list", { name: "Provider connections" });
    expect(within(connections).getByText("openai-prod")).toBeInTheDocument();
    expect(within(connections).queryByText("pg")).not.toBeInTheDocument();
  });

  it("shows aggregate 24-hour usage only: totals, per-endpoint counts and the new limit keys, never payloads or traces", async () => {
    seedServingEndpoint("support-bot", {}, {
      rate_limits: [
        { key: "group", principal: "analysts", tokens: 5000, renewal_period: "minute" },
        { key: "service_principal", principal: "etl-bot", calls: 10, renewal_period: "minute" },
      ],
      fallback: ["support-bot-1"],
      inference_table: { enabled: true, catalog: "main", schema: "ai", table_prefix: "bot" },
    });
    seedServingEndpoint("search");
    ai.current.usage["support-bot"] = [
      { start: 1, requests: 40, input_tokens: 300, output_tokens: 100, errors: 2, p95_ms: 900 },
      { start: 2, requests: 10, input_tokens: 50, output_tokens: 50, errors: 0, p95_ms: 1500 },
    ];
    ai.current.usage["search"] = [{ start: 1, requests: 50, input_tokens: 10, output_tokens: 0, errors: 0, p95_ms: 200 }];
    renderWithProviders(<GatewayPage />, { url: "/w/default/ai-gateway" });

    const tiles = await screen.findByRole("region", { name: "Usage, last 24 hours" });
    const tile = (label: string) => within(tiles).getByText(label).closest(".shadow-card")!;
    await waitFor(() => expect(tile("Requests 24 h")).toHaveTextContent("100"));
    expect(tile("Tokens 24 h")).toHaveTextContent("510");
    expect(tile("Errors 24 h")).toHaveTextContent("2.0% of requests");
    expect(tile("p95 latency 24 h")).toHaveTextContent("1 s");
    expect(tile("Endpoints")).toHaveTextContent("0 with guardrails, 1 with rate limits");

    const table = screen.getByRole("table", { name: "Gateway settings by endpoint" });
    const bot = within(table).getByRole("row", { name: /support-bot/ });
    expect(within(bot).getByText("5000 tokens a minute for group analysts")).toBeInTheDocument();
    expect(within(bot).getByText("10 calls a minute for service principal etl-bot")).toBeInTheDocument();
    expect(within(bot).getByText("fallback to 1 entity")).toBeInTheDocument();
    expect(within(bot).getByText("inference table")).toBeInTheDocument();
    expect(bot).toHaveTextContent("50");
    expect(bot).toHaveTextContent("500");
    // Links go to each endpoint's settings, never to its traces or payloads.
    expect(screen.getAllByRole("link").map((a) => a.getAttribute("href"))).not.toContainEqual(expect.stringMatching(/tab=(traces|inference)/));
  });

  it("says so when the provider connections cannot be listed, instead of showing none", async () => {
    seedServingEndpoint("support-bot");
    server.use(
      http.get("*/api/2.1/unity-catalog/connections", () => HttpResponse.json({ error_code: "INTERNAL_ERROR", message: "internal error" }, { status: 500 })),
    );
    renderWithProviders(<GatewayPage />, { url: "/w/default/ai-gateway" });
    expect(await screen.findByText("Something went wrong on the server")).toBeInTheDocument();
    expect(screen.queryByText("No provider connections you can see.")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Retry" })).toBeInTheDocument();
  });

  it("shows an SDK example with the data plane's gateway URL and a placeholder token only", async () => {
    seedServingEndpoint("support-bot");
    const { user } = renderWithProviders(<GatewayPage />, { url: "/w/default/ai-gateway" });
    const example = await screen.findByLabelText("SDK example");
    // DataToken.ai_gateway_url names the workspace's AI gateway.
    await waitFor(() => expect(example).toHaveTextContent('base_url="http://ai-gateway.test/api/1.0/ai/v1"'));
    expect(example).toHaveTextContent(`api_key="${TOKEN_PLACEHOLDER}"`);
    expect(await screen.findByText(/model="support-bot"/)).toBeInTheDocument();
    await user.click(screen.getByRole("combobox", { name: "Language" }));
    await user.click(await screen.findByRole("option", { name: "curl" }));
    expect(screen.getByLabelText("SDK example")).toHaveTextContent("Authorization: Bearer <your-token>");
    for (const language of ["python", "typescript", "curl"] as const) {
      expect(sdkSnippet(language, "http://gw/v1", "m")).not.toMatch(/sk-|token-\d/);
    }
  });
});

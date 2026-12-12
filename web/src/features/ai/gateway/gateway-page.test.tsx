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

import { screen, within } from "@testing-library/react";
import { ai, seedServingEndpoint } from "@/test/msw/fake-ai";
import { seedCatalog, seedSchema } from "@/test/msw/fake-db";
import { seedObjectAcl } from "@/test/msw/fake-permissions";
import { seedModel, ucObjects } from "@/test/msw/fake-uc-objects";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { ServingDetail } from "./serving-detail";
import { ServingPage } from "./serving-page";

type User = ReturnType<typeof renderWithProviders>["user"];

async function pick(user: User, label: string, option: string | RegExp) {
  await user.click(screen.getByRole("combobox", { name: label }));
  await user.click(await screen.findByRole("option", { name: option }));
}

function seedModels() {
  seedCatalog("main");
  seedSchema("main", "ml");
  seedModel("main", "ml", "churn", [{}, {}], { aliases: [{ alias_name: "champion", version_num: 2 }] });
}

describe("ServingPage", () => {
  it("lists endpoints with state, served entities, traffic and the caller's level", async () => {
    seedServingEndpoint("churn-api", {}, {
      served_entities: [
        { name: "a", entity_name: "main.ml.churn", entity_version: "1" },
        { name: "b", entity_name: "openai-prod", external_model: { connection: "openai-prod", provider_model: "gpt-4o-mini", task: "chat" } },
      ],
      traffic: [
        { served_entity: "a", percentage: 80 },
        { served_entity: "b", percentage: 20 },
      ],
    });
    seedServingEndpoint("hidden", { creator: "carol" });
    renderWithProviders(<ServingPage />, { url: "/w/default/serving" });
    const table = await screen.findByRole("table", { name: "Serving endpoints" });
    const row = await within(table).findByRole("row", { name: /churn-api/ });
    expect(within(row).getByRole("link", { name: "churn-api" })).toHaveAttribute("href", "/w/default/serving/churn-api");
    expect(within(row).getByText("Ready")).toBeInTheDocument();
    expect(within(row).getByText("main.ml.churn v1")).toBeInTheDocument();
    expect(within(row).getByText("80%")).toBeInTheDocument();
    expect(within(row).getByText("openai-prod: gpt-4o-mini (chat)")).toBeInTheDocument();
    expect(within(row).getByText("CAN_MANAGE")).toBeInTheDocument();
    expect(within(table).queryByText("hidden")).not.toBeInTheDocument();
  });

  it("creates an endpoint on a model alias and an external model, refusing a split that does not sum to 100", async () => {
    seedModels();
    ucObjects.current.connections.push({ name: "openai-prod", connection_type: "OPENAI_COMPATIBLE", options: { base_url: "https://api.example.test/v1" }, owner: "ann" });
    const { user } = renderWithProviders(<ServingPage />, { url: "/w/default/serving" });
    await screen.findByRole("table", { name: "Serving endpoints" });
    await user.click(screen.getAllByRole("button", { name: "Create endpoint" })[0]!);
    const panel = await screen.findByRole("dialog", { name: "Create serving endpoint" });
    await user.type(within(panel).getByLabelText("Name"), "churn-api");
    await pick(user, "Served entity 1 model", "main.ml.churn");
    await pick(user, "Served entity 1 version", "@champion (version 2)");

    await user.click(within(panel).getByRole("button", { name: "Add served entity" }));
    await pick(user, "Served entity 2 serves", "External model (provider connection)");
    await pick(user, "Served entity 2 connection", /openai-prod/);
    await user.type(within(panel).getByLabelText("Served entity 2 provider model"), "gpt-4o-mini");
    const second = within(panel).getByLabelText("Served entity 2 traffic");
    await user.clear(second);
    await user.type(second, "40");
    await user.click(within(panel).getByRole("button", { name: "Create" }));
    expect(await within(panel).findByText("Traffic adds up to 90%; it must be exactly 100%.")).toBeInTheDocument();
    expect(ai.current.calls).toHaveLength(0);

    await user.clear(second);
    await user.type(second, "50");
    await user.click(within(panel).getByRole("button", { name: "Create" }));
    expect(await screen.findByText(/Endpoint churn-api created/)).toBeInTheDocument();
    expect(ai.current.calls[0]).toMatchObject({
      op: "createServingEndpoint",
      body: {
        name: "churn-api",
        served_entities: [
          { name: "churn-champion", entity_name: "main.ml.churn", entity_version: "champion", compute_size: "Small", scale_to_zero: true },
          { name: "openai-prod-gpt-4o-mini", entity_name: "openai-prod", external_model: { connection: "openai-prod", provider_model: "gpt-4o-mini", task: "chat" } },
        ],
        traffic: [
          { served_entity: "churn-champion", percentage: 50 },
          { served_entity: "openai-prod-gpt-4o-mini", percentage: 50 },
        ],
        usage_tracking: true,
        payload_logging: false,
      },
    });
    expect(currentUrl().pathname).toBe("/w/default/serving/churn-api");
  });
});

describe("ServingDetail", () => {
  it("saves rate limits by key with a principal, payload logging and guardrails with PII masking", async () => {
    seedServingEndpoint("churn-api", {}, { fallback: ["churn-api-1"] });
    const { user } = renderWithProviders(<ServingDetail name="churn-api" />, { url: "/w/default/serving/churn-api?tab=gateway" });
    const form = await screen.findByRole("form", { name: "Gateway settings" });
    await user.click(within(form).getByRole("button", { name: "Add limit" }));
    await user.type(within(form).getByLabelText("Limit 1 calls a minute"), "60");
    await user.click(within(form).getByRole("button", { name: "Add limit" }));
    await pick(user, "Limit 2 applies to", "Group");
    await user.type(within(form).getByLabelText("Limit 2 tokens a minute"), "5000");
    await user.click(within(form).getByRole("button", { name: "Save gateway settings" }));
    expect(await within(form).findByText("Name the group.")).toBeInTheDocument();
    expect(ai.current.calls.some((c) => c.op === "updateServingEndpointConfig")).toBe(false);

    await user.type(within(form).getByLabelText("Limit 2 group"), "analysts");
    await user.click(within(form).getByLabelText("Payload logging"));
    await user.type(within(form).getByLabelText("Blocked keywords"), "project falcon{enter}salary");
    await pick(user, "PII handling", "Mask PII in requests and answers");
    await user.click(within(form).getByRole("button", { name: "Save gateway settings" }));
    expect(await screen.findByText("Gateway settings of churn-api saved.")).toBeInTheDocument();
    const put = ai.current.calls.find((c) => c.op === "updateServingEndpointConfig");
    expect(put?.body).toMatchObject({
      served_entities: [{ name: "churn-api-1" }],
      fallback: ["churn-api-1"],
      rate_limits: [
        { key: "principal", calls: 60, renewal_period: "minute" },
        { key: "group", principal: "analysts", tokens: 5000, renewal_period: "minute" },
      ],
      payload_logging: true,
      usage_tracking: true,
      guardrails: { blocked_keywords: ["project falcon", "salary"], pii: "mask" },
    });
  });

  it("shows gateway settings read-only to a CAN_VIEW holder, with the reason, and refuses the query box", async () => {
    seedServingEndpoint("churn-api", { creator: "carol" }, { rate_limits: [{ key: "user", principal: "bob", calls: 5, renewal_period: "minute" }] });
    ai.current.levels["ann:churn-api"] = "CAN_VIEW";
    const { user } = renderWithProviders(<ServingDetail name="churn-api" />, { url: "/w/default/serving/churn-api?tab=gateway" });
    const form = await screen.findByRole("form", { name: "Gateway settings" });
    expect(within(form).getByText(/needs CAN_MANAGE on this endpoint/)).toBeInTheDocument();
    expect(within(form).getByLabelText("Payload logging")).toBeDisabled();
    expect(within(form).getByLabelText("Limit 1 user")).toHaveValue("bob");
    expect(within(form).getByLabelText("Limit 1 user")).toBeDisabled();
    expect(within(form).getByRole("button", { name: "Add limit" })).toBeDisabled();
    expect(within(form).getByRole("button", { name: "Save gateway settings" })).toBeDisabled();
    expect(within(form).getByText("Needs CAN_MANAGE on this endpoint.")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Delete" })).not.toBeInTheDocument();
    await user.click(screen.getByRole("tab", { name: "Query" }));
    expect(await screen.findByText(/needs CAN_QUERY on it/)).toBeInTheDocument();
  });

  it("lists the serving endpoint permission levels and grants CAN_QUERY", async () => {
    const endpoint = seedServingEndpoint("churn-api");
    seedObjectAcl("serving-endpoints", endpoint.id!, [{ principal: "ann", level: "CAN_MANAGE" }]);
    const { user } = renderWithProviders(<ServingDetail name="churn-api" />, { url: "/w/default/serving/churn-api?tab=permissions" });
    expect(await screen.findByText(/Levels: CAN_VIEW < CAN_QUERY < CAN_MANAGE/)).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Grant" }));
    const grant = screen.getByRole("dialog", { name: "Grant access" });
    await user.type(within(grant).getByLabelText("Principal"), "bob");
    await pick(user, "Level", "CAN_QUERY");
    await user.click(within(grant).getByRole("button", { name: "Grant" }));
    expect(await screen.findByRole("row", { name: /bob/ })).toHaveTextContent("CAN_QUERY");
  });

  it("sends a test chat through the AI gateway with a data token and shows the answer", async () => {
    seedServingEndpoint("churn-api");
    const { user } = renderWithProviders(<ServingDetail name="churn-api" />, { url: "/w/default/serving/churn-api?tab=query" });
    await user.type(await screen.findByLabelText("Input"), "Will customer 42 churn?");
    await user.click(screen.getByRole("button", { name: "Send" }));
    expect(await screen.findByText("Hello from the gateway.")).toBeInTheDocument();
    const call = ai.current.calls.find((c) => c.op === "queryServingEndpoint");
    expect(call).toMatchObject({ name: "churn-api", body: { messages: [{ role: "user", content: "Will customer 42 churn?" }] } });
    expect(call?.token).toMatch(/^token-/);
  });

  it("charts usage buckets as requests, tokens, errors and p95 latency", async () => {
    seedServingEndpoint("churn-api");
    ai.current.usage["churn-api"] = [
      { start: Date.UTC(2026, 11, 10, 10), requests: 120, input_tokens: 1000, output_tokens: 400, errors: 3, p50_ms: 210, p95_ms: 900 },
      { start: Date.UTC(2026, 11, 10, 11), requests: 80, input_tokens: 500, output_tokens: 100, errors: 0, p50_ms: 190, p95_ms: 1500 },
    ];
    renderWithProviders(<ServingDetail name="churn-api" />, { url: "/w/default/serving/churn-api?tab=usage" });
    const charts = await screen.findByRole("region", { name: "Usage over time" });
    expect(within(charts).getByRole("img", { name: /^Requests: 2 buckets, peak 120/ })).toBeInTheDocument();
    expect(within(charts).getByRole("img", { name: /^Tokens: 2 buckets, peak 1,400/ })).toBeInTheDocument();
    expect(within(charts).getByRole("img", { name: /^p95 latency: 2 buckets, peak 1 s/ })).toBeInTheDocument();
    const tile = (label: string) => screen.getByText(label, { selector: "div.caps" }).closest(".shadow-card")!;
    expect(tile("Requests")).toHaveTextContent("200");
    expect(tile("Tokens")).toHaveTextContent("2,000");
    expect(tile("Errors")).toHaveTextContent("31.5% of requests");
  });

  it("says when the endpoint does not exist", async () => {
    renderWithProviders(<ServingDetail name="nope" />, { url: "/w/default/serving/nope" });
    expect(await screen.findByText("No such serving endpoint")).toBeInTheDocument();
  });
});

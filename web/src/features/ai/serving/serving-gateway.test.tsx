import { screen, waitFor, within } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import { ai, seedServingEndpoint } from "@/test/msw/fake-ai";
import { FAKE_AI_GATEWAY_URL, seedCatalog, seedSchema } from "@/test/msw/fake-db";
import { server } from "@/test/msw/server";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { ServingDetail } from "./serving-detail";

// Phase 13 tabs of the endpoint page: Traffic & fallback, Inference table,
// and the routing headers on the Query tab.

type User = ReturnType<typeof renderWithProviders>["user"];

async function pick(user: User, label: string, option: string | RegExp) {
  await user.click(screen.getByRole("combobox", { name: label }));
  await user.click(await screen.findByRole("option", { name: option }));
}

const THREE = {
  served_entities: [
    { name: "primary", entity_name: "openai-prod", external_model: { connection: "openai-prod", provider_model: "gpt-4o-mini", task: "chat" as const } },
    { name: "backup", entity_name: "azure", external_model: { connection: "azure", provider_model: "gpt-4o-mini", task: "chat" as const } },
    { name: "local", entity_name: "main.ml.churn", entity_version: "2" },
  ],
  traffic: [
    { served_entity: "primary", percentage: 100 },
    { served_entity: "backup", percentage: 0 },
    { served_entity: "local", percentage: 0 },
  ],
};

const lastPut = () => ai.current.calls.filter((c) => c.op === "updateServingEndpointConfig").at(-1);

describe("Traffic & fallback tab", () => {
  it("edits the split with a bar, orders the fallback list and saves the whole config", async () => {
    seedServingEndpoint("chat", {}, { ...THREE, rate_limits: [{ key: "endpoint", calls: 100, renewal_period: "minute" }] });
    const { user } = renderWithProviders(<ServingDetail name="chat" />, { url: "/w/default/serving/chat?tab=traffic" });
    const form = await screen.findByRole("form", { name: "Traffic and fallback" });
    expect(within(form).getByRole("img", { name: "Traffic split: primary 100%, backup 0%, local 0%" })).toBeInTheDocument();

    const backup = within(form).getByLabelText("backup traffic");
    await user.clear(backup);
    await user.type(backup, "30");
    await user.click(within(form).getByRole("button", { name: "Save traffic" }));
    expect(await within(form).findByText("Traffic adds up to 130%; it must be exactly 100%.")).toBeInTheDocument();
    const primary = within(form).getByLabelText("primary traffic");
    await user.clear(primary);
    await user.type(primary, "70");
    expect(within(form).getByRole("img", { name: "Traffic split: primary 70%, backup 30%, local 0%" })).toBeInTheDocument();

    expect(within(form).getByText("No fallback: when the picked entity fails, the caller gets its error.")).toBeInTheDocument();
    await pick(user, "Fallback entity to add", "local");
    await user.click(within(form).getByRole("button", { name: "Add to fallback" }));
    await user.click(within(form).getByRole("button", { name: "Add to fallback" })); // the next candidate: primary
    const order = within(form).getByRole("list", { name: "Fallback order" });
    expect(within(order).getAllByRole("listitem").map((li) => li.textContent)).toEqual([expect.stringContaining("local"), expect.stringContaining("primary")]);
    await user.click(within(order).getByRole("button", { name: "Move primary up" }));
    await user.click(within(order).getByRole("button", { name: "Remove local from fallback" }));
    await pick(user, "Fallback entity to add", "backup");
    await user.click(within(form).getByRole("button", { name: "Add to fallback" }));
    expect(within(form).getByRole("combobox", { name: "Fallback entity to add" })).toHaveTextContent("local");

    await user.click(within(form).getByRole("button", { name: "Save traffic" }));
    expect(await screen.findByText("Traffic of chat saved.")).toBeInTheDocument();
    expect(lastPut()?.body).toEqual({
      ...THREE,
      traffic: [
        { served_entity: "primary", percentage: 70 },
        { served_entity: "backup", percentage: 30 },
        { served_entity: "local", percentage: 0 },
      ],
      fallback: ["primary", "backup"],
      rate_limits: [{ key: "endpoint", calls: 100, renewal_period: "minute" }],
      usage_tracking: true,
      payload_logging: false,
      guardrails: null,
    });
  });

  it("is read-only below CAN_MANAGE with the reason on the disabled save", async () => {
    seedServingEndpoint("chat", { creator: "carol" }, { ...THREE, fallback: ["backup"] });
    ai.current.levels["ann:chat"] = "CAN_QUERY";
    renderWithProviders(<ServingDetail name="chat" />, { url: "/w/default/serving/chat?tab=traffic" });
    const form = await screen.findByRole("form", { name: "Traffic and fallback" });
    expect(within(form).getByText(/changing them needs CAN_MANAGE on this endpoint/)).toBeInTheDocument();
    expect(within(form).getByLabelText("primary traffic")).toBeDisabled();
    expect(within(form).getByRole("button", { name: "Remove backup from fallback" })).toBeDisabled();
    expect(within(form).getByRole("button", { name: "Save traffic" })).toBeDisabled();
    expect(within(form).getByText("Needs CAN_MANAGE on this endpoint.")).toBeInTheDocument();
  });
});

describe("Inference table tab", () => {
  it("enables the table in a picked schema, previewing both table names", async () => {
    seedCatalog("main");
    seedSchema("main", "ai_logs");
    seedServingEndpoint("churn-api");
    const { user } = renderWithProviders(<ServingDetail name="churn-api" />, { url: "/w/default/serving/churn-api?tab=inference" });
    const form = await screen.findByRole("form", { name: "Inference table" });
    await user.click(within(form).getByLabelText(/Log requests and traces to tables/));
    await user.click(within(form).getByRole("button", { name: "Save inference table" }));
    expect(await within(form).findByText("Pick the catalog and schema the tables go in.")).toBeInTheDocument();

    await pick(user, "Location catalog", "main");
    await pick(user, "Location schema", "ai_logs");
    const prefix = within(form).getByLabelText("Table prefix");
    expect(prefix).toHaveValue("churn_api");
    await user.type(prefix, "-x");
    expect(within(form).getByText("Pick a catalog, a schema and a valid prefix to see the table names.")).toBeInTheDocument();
    await user.click(within(form).getByRole("button", { name: "Save inference table" }));
    expect(await within(form).findByText("Letters, digits and _ only.")).toBeInTheDocument();
    await user.clear(prefix);
    await user.type(prefix, "churn");
    const names = within(form).getByLabelText("Table names");
    expect(names).toHaveTextContent("main.ai_logs.churn_payload");
    expect(names).toHaveTextContent("main.ai_logs.churn_traces");
    await user.click(within(form).getByRole("button", { name: "Save inference table" }));
    expect(await screen.findByText("Inference table of churn-api enabled.")).toBeInTheDocument();
    expect(lastPut()?.body).toMatchObject({
      served_entities: [{ name: "churn-api-1" }],
      inference_table: { enabled: true, catalog: "main", schema: "ai_logs", table_prefix: "churn" },
    });
  });

  it("shows a refusal (no CREATE TABLE, a foreign table) with what to do", async () => {
    seedServingEndpoint("churn-api", {}, { inference_table: { enabled: false, catalog: "main", schema: "ai", table_prefix: "churn" } });
    server.use(
      http.put("*/api/1.0/lake/serving-endpoints/:name", () =>
        HttpResponse.json({ error_code: "PERMISSION_DENIED", message: "PERMISSION_DENIED: needs CREATE TABLE on schema main.ai" }, { status: 403 }),
      ),
    );
    const { user } = renderWithProviders(<ServingDetail name="churn-api" />, { url: "/w/default/serving/churn-api?tab=inference" });
    const form = await screen.findByRole("form", { name: "Inference table" });
    await user.click(within(form).getByLabelText(/Log requests and traces to tables/));
    await user.click(within(form).getByRole("button", { name: "Save inference table" }));
    expect(await within(form).findByText("needs CREATE TABLE on schema main.ai")).toBeInTheDocument();
    expect(within(form).getByText(/Enabling needs CREATE TABLE on main.ai/)).toBeInTheDocument();
  });

  it("links the tables the endpoint created to the Catalog, read-only for CAN_VIEW", async () => {
    seedServingEndpoint(
      "churn-api",
      { creator: "carol", inference_tables: { payload_table: "main.ai.churn_payload", traces_table: "main.ai.churn_traces" } },
      { inference_table: { enabled: false, catalog: "main", schema: "ai", table_prefix: "churn" } },
    );
    ai.current.levels["ann:churn-api"] = "CAN_VIEW";
    renderWithProviders(<ServingDetail name="churn-api" />, { url: "/w/default/serving/churn-api?tab=inference" });
    const tables = await screen.findByRole("list", { name: "Inference tables" });
    expect(within(tables).getByRole("link", { name: "main.ai.churn_traces" })).toHaveAttribute("href", "/w/default/catalog/main/ai/churn_traces");
    expect(within(tables).getByRole("link", { name: "main.ai.churn_payload" })).toHaveAttribute("href", "/w/default/catalog/main/ai/churn_payload");
    expect(screen.getByText(/Owned by carol/)).toBeInTheDocument();
    const form = screen.getByRole("form", { name: "Inference table" });
    expect(within(form).getByLabelText(/Log requests and traces to tables/)).toBeDisabled();
    expect(within(form).getByRole("button", { name: "Save inference table" })).toBeDisabled();
  });
});

describe("Query tab routing", () => {
  it("names the served entity that answered and the fallback, and opens the trace", async () => {
    seedServingEndpoint("chat", {}, { ...THREE, inference_table: { enabled: true, catalog: "main", schema: "ai", table_prefix: "chat" } });
    const traceId = "0af7651916cd43dd8448eb211c80319c";
    server.use(
      http.post(`${FAKE_AI_GATEWAY_URL}/api/1.0/ai/serving-endpoints/:name/invocations`, () =>
        HttpResponse.json(
          { choices: [{ message: { role: "assistant", content: "From the backup." } }] },
          { headers: { "x-lake-served-entity": "backup", "x-lake-fallback-from": "primary", "x-lake-trace-id": traceId } },
        ),
      ),
      http.get(`${FAKE_AI_GATEWAY_URL}/api/1.0/ai/serving-endpoints/:name/traces`, () => HttpResponse.json({ traces: [] })),
      http.get(`${FAKE_AI_GATEWAY_URL}/api/1.0/ai/serving-endpoints/:name/traces/:id`, () => HttpResponse.json({ trace_id: traceId, spans: [] })),
    );
    const { user } = renderWithProviders(<ServingDetail name="chat" />, { url: "/w/default/serving/chat?tab=query" });
    await user.type(await screen.findByLabelText("Input"), "Hi");
    await user.click(screen.getByRole("button", { name: "Send" }));
    expect(await screen.findByText("From the backup.")).toBeInTheDocument();
    const routing = screen.getByLabelText("Routing");
    expect(routing).toHaveTextContent("Answered by backup");
    expect(routing).toHaveTextContent("after fallback from primary");
    await user.click(within(routing).getByRole("button", { name: "Open trace" }));
    await waitFor(() => expect(currentUrl().searchParams.get("tab")).toBe("traces"));
    expect(currentUrl().searchParams.get("drawer")).toBe(`trace:${traceId}`);
  });

  it("shows how long to wait when a rate limit is used up", async () => {
    seedServingEndpoint("chat");
    server.use(
      http.post(`${FAKE_AI_GATEWAY_URL}/api/1.0/ai/serving-endpoints/:name/invocations`, () =>
        HttpResponse.json({ error_code: "RESOURCE_EXHAUSTED", message: "rate limit per caller reached" }, { status: 429, headers: { "retry-after": "12" } }),
      ),
    );
    const { user } = renderWithProviders(<ServingDetail name="chat" />, { url: "/w/default/serving/chat?tab=query" });
    await user.type(await screen.findByLabelText("Input"), "Hi");
    await user.click(screen.getByRole("button", { name: "Send" }));
    expect(await screen.findByText("rate limit per caller reached. Try again in 12 s.")).toBeInTheDocument();
  });
});

import { screen, waitFor, within } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import type { AgentConfig } from "@/lib/api/endpoints/ai-agents";
import { ai, seedServingEndpoint } from "@/test/msw/fake-ai";
import { useFakeAgents } from "@/test/msw/fake-agents";
import { db, FAKE_AI_GATEWAY_URL, seedCatalog, seedSchema } from "@/test/msw/fake-db";
import { seedModel, ucObjects } from "@/test/msw/fake-uc-objects";
import { server } from "@/test/msw/server";
import { renderWithProviders } from "@/test/render";
import { ModelVersionsPanel } from "../models/model-versions-panel";
import { AgentsPage } from "./agents-page";

const TRACE = "4bf92f3577b34da6a3ce929d0e0e4736";
const AGENT: AgentConfig = {
  chat_endpoint: "gpt-chat",
  system_prompt: "Answer order questions.",
  tools: [{ type: "uc_function", ref: "main.sales.lookup_order", description: "Finds one order" }],
  max_steps: 6,
  temperature: null,
  warehouse_id: null,
};

function seedAgent() {
  seedCatalog("main");
  seedSchema("main", "ml");
  seedModel("main", "ml", "bot", [{ kind: "model" }, { kind: "agent", agent: AGENT }]);
  seedServingEndpoint("gpt-chat", {}, { served_entities: [{ name: "gpt", entity_name: "openai", external_model: { connection: "openai", provider_model: "gpt-x", task: "chat" } }] });
  seedServingEndpoint("support", {}, { served_entities: [{ name: "support-1", entity_name: "main.ml.bot", entity_version: "2" }] });
  seedServingEndpoint("plain", {}, { served_entities: [{ name: "plain-1", entity_name: "main.ml.bot", entity_version: "1" }] });
}

const encoder = new TextEncoder();
const event = (name: string, data: unknown) => encoder.encode(`event: ${name}\ndata: ${JSON.stringify(data)}\n\n`);

/** An agent stream that sends two steps, waits for `release`, then the completion. */
function serveAgentStream() {
  let release!: () => void;
  const gate = new Promise<void>((resolve) => (release = resolve));
  const bodies: unknown[] = [];
  server.use(
    http.post(`${FAKE_AI_GATEWAY_URL}/api/1.0/ai/v1/chat/completions`, async ({ request }) => {
      bodies.push(await request.json());
      const stream = new ReadableStream<Uint8Array>({
        async start(controller) {
          controller.enqueue(event("step", { index: 0, type: "model", name: "gpt-chat", status: "ok", tool_calls: 1, input_tokens: 120, output_tokens: 18, duration_ms: 640 }));
          controller.enqueue(
            event("step", { index: 1, type: "tool", name: "main.sales.lookup_order", status: "error", arguments: { order_id: 7 }, output: "PERMISSION_DENIED: EXECUTE needed", duration_ms: 35 }),
          );
          await gate;
          controller.enqueue(event("completion", { choices: [{ message: { role: "assistant", content: "Order 7 shipped." }, finish_reason: "stop" }], steps: [] }));
          controller.enqueue(encoder.encode("data: [DONE]\n\n"));
          controller.close();
        },
      });
      return new HttpResponse(stream, { headers: { "content-type": "text/event-stream", "x-lake-trace-id": TRACE } });
    }),
  );
  return { release, bodies };
}

describe("AgentsPage", () => {
  beforeEach(() => useFakeAgents());

  it("lists only endpoints that serve an agent version and streams each step of a test run", async () => {
    seedAgent();
    const { release, bodies } = serveAgentStream();
    const { user } = renderWithProviders(<AgentsPage />, { url: "/w/default/agents" });
    const table = await screen.findByRole("table", { name: "Agent endpoints" });
    expect(await within(table).findByRole("row", { name: /support/ })).toHaveTextContent("main.ml.bot v2");
    expect(within(table).queryByRole("row", { name: /plain/ })).not.toBeInTheDocument();
    expect(within(table).queryByRole("link", { name: "gpt-chat" })).not.toBeInTheDocument();
    expect(screen.getByRole("region", { name: "Agent definition" })).toHaveTextContent("main.sales.lookup_order");

    await user.type(screen.getByLabelText("Message"), "Where is order 7?{enter}");
    const steps = await screen.findByRole("list", { name: "Run steps" });
    // Both steps arrive before the answer does.
    const model = await within(steps).findByRole("listitem", { name: "Step 1: model gpt-chat" });
    expect(model).toHaveTextContent("120 tokens in, 18 out - asked for 1 tool call - 640 ms");
    const tool = within(steps).getByRole("listitem", { name: "Step 2: tool main.sales.lookup_order, error" });
    expect(within(tool).getByLabelText("Arguments of step 2")).toHaveTextContent('"order_id": 7');
    expect(within(tool).getByLabelText("Output of step 2")).toHaveTextContent("PERMISSION_DENIED: EXECUTE needed");
    expect(within(steps).getByText("Working...")).toBeInTheDocument();
    expect(screen.queryByText("Order 7 shipped.")).not.toBeInTheDocument();

    release();
    expect(await screen.findByText("Order 7 shipped.")).toBeInTheDocument();
    // The streamed steps stay when the completion carries none.
    expect(within(screen.getByRole("list", { name: "Run steps" })).getAllByRole("listitem")).toHaveLength(2);
    expect(screen.getByRole("link", { name: `Trace ${TRACE}` })).toHaveAttribute("href", `/w/default/serving/support?tab=traces&drawer=trace%3A${TRACE}`);
    expect(bodies[0]).toEqual({ model: "support", stream: true, messages: [{ role: "user", content: "Where is order 7?" }] });
  });

  it("disables the test chat with the reason without CAN_QUERY", async () => {
    seedAgent();
    ai.current.levels["ann:support"] = "CAN_VIEW";
    renderWithProviders(<AgentsPage />, { url: "/w/default/agents?endpoint=support" });
    expect(await screen.findByLabelText("Message")).toBeDisabled();
    expect(screen.getByRole("button", { name: "Send" })).toBeDisabled();
    expect(screen.getAllByText("Needs CAN_QUERY on this endpoint.").length).toBeGreaterThan(0);
  });

  it("shows a refused run as the access cue, not the raw error", async () => {
    seedAgent();
    server.use(http.post(`${FAKE_AI_GATEWAY_URL}/api/1.0/ai/v1/chat/completions`, () => HttpResponse.json({ error_code: "PERMISSION_DENIED", message: "PERMISSION_DENIED: internal detail" }, { status: 403 })));
    const { user } = renderWithProviders(<AgentsPage />, { url: "/w/default/agents" });
    await user.type(await screen.findByLabelText("Message"), "Hi{enter}");
    expect(await screen.findByText("You don't have CAN_QUERY on support")).toBeInTheDocument();
    expect(screen.queryByText(/internal detail/)).not.toBeInTheDocument();
  });
});

describe("agent versions on the model page", () => {
  beforeEach(() => useFakeAgents());

  function renderPanel() {
    return renderWithProviders(<ModelVersionsPanel name="main.ml.bot" model={ucObjects.current.models[0]} onClose={() => undefined} onServe={() => undefined} />, { url: "/w/default/models?model=main.ml.bot" });
  }

  it("marks agent versions, shows the definition and registers the next version from it", async () => {
    seedAgent();
    const { user } = renderPanel();
    const versions = await screen.findByRole("table", { name: "Versions of main.ml.bot" });
    expect(await within(versions).findByRole("row", { name: /^2/ })).toHaveTextContent("agent");
    expect(within(versions).getByRole("row", { name: /^1/ })).not.toHaveTextContent("agent");
    const definition = screen.getByRole("region", { name: "Agent definition of version 2" });
    expect(definition).toHaveTextContent("gpt-chat");
    expect(definition).toHaveTextContent("Answer order questions.");

    await user.click(await screen.findByRole("button", { name: "New agent version" }));
    const form = await screen.findByRole("dialog", { name: "New agent version" });
    expect(within(form).getByRole("combobox", { name: "Chat endpoint" })).toHaveTextContent("gpt-chat");
    expect(within(form).getByLabelText("Tool 1 reference")).toHaveValue("main.sales.lookup_order");
    const steps = within(form).getByLabelText("Max steps");
    await user.clear(steps);
    await user.type(steps, "25");
    await user.clear(within(form).getByLabelText("Tool 1 reference"));
    await user.type(within(form).getByLabelText("Tool 1 reference"), "lookup_order");
    await user.click(within(form).getByRole("button", { name: "Register" }));
    expect(within(form).getByText("A whole number from 1 to 20.")).toBeInTheDocument();
    expect(within(form).getByText("A full name: catalog.schema.function.")).toBeInTheDocument();

    await user.clear(steps);
    await user.type(steps, "4");
    await user.clear(within(form).getByLabelText("Tool 1 reference"));
    await user.type(within(form).getByLabelText("Tool 1 reference"), "main.sales.find_order");
    await user.click(within(form).getByRole("button", { name: "Add tool" }));
    await user.type(within(form).getByLabelText("Tool 2 reference"), "main.docs.faq_index");
    await user.click(within(form).getByRole("combobox", { name: "Tool 2 type" }));
    await user.click(await screen.findByRole("option", { name: "Vector index" }));
    await user.click(within(form).getByRole("button", { name: "Register" }));

    await waitFor(() => expect(ucObjects.current.versions["main.ml.bot"]).toHaveLength(3));
    expect(ucObjects.current.versions["main.ml.bot"]![2]!.agent).toEqual({
      chat_endpoint: "gpt-chat",
      system_prompt: "Answer order questions.",
      tools: [
        { type: "uc_function", ref: "main.sales.find_order", description: "Finds one order" },
        { type: "vector_search", ref: "main.docs.faq_index", description: null },
      ],
      max_steps: 4,
      temperature: null,
      warehouse_id: null,
    });
    expect(await screen.findByRole("region", { name: "Agent definition of version 3" })).toHaveTextContent("main.docs.faq_index");
  });

  it("disables New agent version with the reason without CREATE MODEL VERSION", async () => {
    seedAgent();
    db.current.effective["registered_model:main.ml.bot:ann"] = [];
    renderPanel();
    await screen.findByRole("region", { name: "Agent definition of version 2" });
    await waitFor(() => expect(screen.getByRole("button", { name: "New agent version" })).toBeDisabled());
    expect(screen.getByText("Needs CREATE MODEL VERSION on main.ml.bot.")).toBeInTheDocument();
  });
});

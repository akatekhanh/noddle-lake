import { screen, waitFor, within } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import { seedServingEndpoint } from "@/test/msw/fake-ai";
import { agents, seedDataset, useFakeAgents } from "@/test/msw/fake-agents";
import { db, FAKE_AI_GATEWAY_URL, seedCatalog, seedSchema } from "@/test/msw/fake-db";
import { seedModel } from "@/test/msw/fake-uc-objects";
import { server } from "@/test/msw/server";
import { renderWithProviders } from "@/test/render";
import { emptyLabel, latestLabels, toAssessment, validateLabel } from "./label";
import { queueRows } from "./queue-tab";
import { ReviewPage } from "./review-page";

const GATEWAY = `${FAKE_AI_GATEWAY_URL}/api/1.0/ai/serving-endpoints`;
const A = "a".repeat(32);
const B = "b".repeat(32);
const US = 1_765_000_000_000_000;
const DATASET = "main.eval.support_ds";

const summary = (trace_id: string, root_span = "invoke_agent support", start = US) => ({ trace_id, root_span, start_time_us: start, duration_ms: 800, span_count: 4, error_count: 0, principal: "bob" });
const label = (trace_id: string, rating: "up" | "down", at: number, labeler = "ann") => ({ assessment_id: `${trace_id}-${at}`, trace_id, rating, labeler, at });

function seedAgent(inference = true) {
  seedCatalog("main");
  seedSchema("main", "ml");
  seedModel("main", "ml", "bot", [{ kind: "agent", agent: { chat_endpoint: "gpt-chat", max_steps: 8 } }]);
  seedServingEndpoint(
    "support",
    { inference_tables: { payload_table: "main.ai.support_payload", traces_table: "main.ai.support_traces" } },
    { served_entities: [{ name: "support-1", entity_name: "main.ml.bot" }], inference_table: { enabled: inference, catalog: "main", schema: "ai", table_prefix: "support" } },
  );
}

function serveTraces() {
  server.use(
    http.get(`${GATEWAY}/:name/traces`, () => HttpResponse.json({ traces: [summary(A, "invoke_agent support", US + 10), summary(B), summary("c".repeat(32), "chat gpt-chat")] })),
    http.get(`${GATEWAY}/:name/traces/:id`, ({ params }) =>
      HttpResponse.json({
        trace_id: params.id,
        spans: [
          { trace_id: params.id, span_id: "r", name: "invoke_agent support", start_time_us: US, end_time_us: US + 800_000, attributes: {} },
          { trace_id: params.id, span_id: "m", parent_span_id: "r", name: "chat gpt-chat", start_time_us: US, end_time_us: US + 300_000, attributes: { "lake.agent.step": 0 } },
          { trace_id: params.id, span_id: "t", parent_span_id: "r", name: "execute_tool main.sales.lookup", start_time_us: US + 300_000, end_time_us: US + 350_000, attributes: { "lake.agent.step": 1, "gen_ai.tool.name": "main.sales.lookup" } },
          { trace_id: params.id, span_id: "x", parent_span_id: "r", name: "respond support", start_time_us: US + 790_000, end_time_us: US + 800_000, attributes: { "lake.agent.request": "Where is order 7?", "lake.agent.response": "It shipped." } },
        ],
      }),
    ),
  );
}

describe("review labels", () => {
  it("needs a rating and sends the label with the run's question and answer", () => {
    expect(validateLabel(emptyLabel()).rating).toBeTruthy();
    expect(validateLabel({ ...emptyLabel(), rating: "down" })).toEqual({});
    expect(toAssessment(A, { rating: "down", rationale: " wrong order ", expected: "", dataset: DATASET }, { request: "q", response: "r" })).toEqual({
      trace_id: A,
      rating: "down",
      rationale: "wrong order",
      expected_response: null,
      request: "q",
      response: "r",
      dataset: DATASET,
    });
  });

  it("marks queued runs with their newest label and filters to the ones left", () => {
    const labels = [label(A, "down", 1), label(A, "up", 5, "carol")];
    expect(latestLabels(labels).get(A)?.labeler).toBe("carol");
    const rows = queueRows([summary(A), summary(B), summary("c".repeat(32), "chat x")], labels, false)!;
    expect(rows.map((r) => [r.trace_id, r.label?.rating ?? null])).toEqual([
      [A, "up"],
      [B, null],
    ]);
    expect(queueRows([summary(A), summary(B)], labels, true)!.map((r) => r.trace_id)).toEqual([B]);
    expect(queueRows(undefined, labels, false)).toBeUndefined();
  });
});

describe("ReviewPage", () => {
  beforeEach(() => useFakeAgents());

  it("queues the agent's runs, marks labeled ones and labels a run into a dataset", async () => {
    seedAgent();
    serveTraces();
    seedDataset(DATASET);
    db.current.effective[`table:${DATASET}:ann`] = [{ privilege: "MODIFY", sources: [] }];
    agents.current.assessments.support = [label(A, "up", 1, "carol")];
    const { user } = renderWithProviders(<ReviewPage />, { url: "/w/default/review" });
    const queue = await screen.findByRole("table", { name: "Review queue" });
    expect(await within(queue).findByLabelText("Labeled good by carol")).toBeInTheDocument();
    expect(within(queue).getAllByRole("row")).toHaveLength(3);
    expect(within(queue).getByText("To label")).toBeInTheDocument();

    await user.click(screen.getByLabelText("To label only"));
    await waitFor(() => expect(within(queue).getAllByRole("row")).toHaveLength(2));
    await user.click(within(queue).getByText("To label"));

    const review = await screen.findByRole("dialog", { name: "Review answer" });
    expect(await within(review).findByRole("region", { name: "Question" })).toHaveTextContent("Where is order 7?");
    expect(within(review).getByRole("region", { name: "Answer" })).toHaveTextContent("It shipped.");
    const steps = within(review).getByRole("list", { name: "Trace steps" });
    expect(within(steps).getAllByRole("listitem").map((li) => li.textContent)).toEqual([expect.stringContaining("gpt-chat"), expect.stringContaining("main.sales.lookup")]);

    const form = within(review).getByRole("form", { name: "Label" });
    await user.click(within(form).getByRole("button", { name: "Save label" }));
    expect(within(form).getByText("Rate the answer: thumbs up or down.")).toBeInTheDocument();
    await user.click(within(form).getByRole("button", { name: "Bad" }));
    expect(within(form).getByRole("button", { name: "Bad" })).toHaveAttribute("aria-pressed", "true");
    await user.type(within(form).getByLabelText(/^Rationale/), "Order 7 is still packing.");
    await user.type(within(form).getByLabelText(/^Expected answer/), "It ships tomorrow.");
    await user.click(within(form).getByRole("combobox", { name: "Add to dataset" }));
    await user.click(await screen.findByRole("option", { name: DATASET }));
    await waitFor(() => expect(within(form).getByRole("button", { name: "Save label" })).toBeEnabled());
    await user.click(within(form).getByRole("button", { name: "Save label" }));

    await waitFor(() => expect(agents.current.labels).toHaveLength(1));
    expect(agents.current.labels[0]).toEqual({
      endpoint: "support",
      body: { trace_id: B, rating: "down", rationale: "Order 7 is still packing.", expected_response: "It ships tomorrow.", request: "Where is order 7?", response: "It shipped.", dataset: DATASET },
    });
    // The queue rereads the labels: nothing is left to label.
    expect(await screen.findByText("Nothing left to label")).toBeInTheDocument();
  });

  it("disables saving a label into a dataset the reviewer may not modify", async () => {
    seedAgent();
    serveTraces();
    seedDataset(DATASET);
    db.current.effective[`table:${DATASET}:ann`] = [];
    const { user } = renderWithProviders(<ReviewPage />, { url: `/w/default/review?drawer=review:${A}` });
    const form = await screen.findByRole("form", { name: "Label" });
    await user.click(within(form).getByRole("button", { name: "Good" }));
    await user.click(within(form).getByRole("combobox", { name: "Add to dataset" }));
    await user.click(await screen.findByRole("option", { name: DATASET }));
    await waitFor(() => expect(within(form).getByRole("button", { name: "Save label" })).toBeDisabled());
    expect(within(form).getByText(`Adding to ${DATASET} needs MODIFY on it; pick no dataset to label only.`)).toBeInTheDocument();
  });

  it("explains an endpoint without an inference table", async () => {
    seedAgent(false);
    renderWithProviders(<ReviewPage />, { url: "/w/default/review" });
    expect(await screen.findByText("This endpoint records no traces")).toBeInTheDocument();
  });

  it("shows a traces refusal as the SELECT cue", async () => {
    seedAgent();
    server.use(http.get(`${GATEWAY}/:name/traces`, () => HttpResponse.json({ error_code: "PERMISSION_DENIED", message: "PERMISSION_DENIED: raw" }, { status: 403 })));
    renderWithProviders(<ReviewPage />, { url: "/w/default/review" });
    expect(await screen.findByText("You don't have SELECT on main.ai.support_traces")).toBeInTheDocument();
    expect(screen.queryByText(/raw/)).not.toBeInTheDocument();
  });

  it("labels an answer from the chat with its trace id", async () => {
    seedAgent();
    server.use(
      http.post(`${FAKE_AI_GATEWAY_URL}/api/1.0/ai/v1/chat/completions`, () =>
        HttpResponse.json(
          { choices: [{ message: { role: "assistant", content: "It shipped." }, finish_reason: "stop" }], steps: [{ index: 0, type: "model", name: "gpt-chat", status: "ok", duration_ms: 12 }] },
          { headers: { "x-lake-trace-id": A } },
        ),
      ),
    );
    const { user } = renderWithProviders(<ReviewPage />, { url: "/w/default/review?tab=chat" });
    await user.type(await screen.findByLabelText("Message"), "Where is order 7?{enter}");
    expect(await screen.findByText("It shipped.")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Rate this answer good" }));
    const dialog = await screen.findByRole("dialog", { name: "Label this answer" });
    expect(within(dialog).getByRole("button", { name: "Good" })).toHaveAttribute("aria-pressed", "true");
    await user.click(within(dialog).getByRole("button", { name: "Save label" }));
    await waitFor(() => expect(agents.current.labels).toHaveLength(1));
    expect(agents.current.labels[0]!.body).toMatchObject({ trace_id: A, rating: "up", request: "Where is order 7?", response: "It shipped.", dataset: null });
  });
});

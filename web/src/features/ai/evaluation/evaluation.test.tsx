import { screen, waitFor, within } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import { seedServingEndpoint } from "@/test/msw/fake-ai";
import { agents, seedDataset, seedRun, useFakeAgents } from "@/test/msw/fake-agents";
import { db, FAKE_AI_GATEWAY_URL } from "@/test/msw/fake-db";
import { server } from "@/test/msw/server";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { EvaluationPage } from "./evaluation-page";

const TABLE = "main.eval.support_ds";
const TRACE = "4bf92f3577b34da6a3ce929d0e0e4736";
const US = 1_765_000_000_000_000;

function seedEndpoints() {
  seedServingEndpoint("support", {}, { inference_table: { enabled: true, catalog: "main", schema: "ai", table_prefix: "support" } });
  seedServingEndpoint("judge-chat", {}, { served_entities: [{ name: "j", entity_name: "openai", external_model: { connection: "openai", provider_model: "gpt-x", task: "chat" } }] });
}

async function pick(user: ReturnType<typeof renderWithProviders>["user"], scope: HTMLElement, combobox: string, option: string) {
  await user.click(within(scope).getByRole("combobox", { name: combobox }));
  await user.click(await screen.findByRole("option", { name: option }));
}

describe("EvaluationPage", () => {
  beforeEach(() => useFakeAgents());

  it("creates an empty dataset table", async () => {
    const { user } = renderWithProviders(<EvaluationPage />, { url: "/w/default/evaluation" });
    await user.click(await screen.findByRole("button", { name: "New dataset" }));
    const dialog = await screen.findByRole("dialog", { name: "New dataset" });
    await user.type(within(dialog).getByLabelText("Table"), "support_ds");
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(within(dialog).getByText(/A full name: catalog\.schema\.table/)).toBeInTheDocument();
    await user.clear(within(dialog).getByLabelText("Table"));
    await user.type(within(dialog).getByLabelText("Table"), TABLE);
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    const table = await screen.findByRole("table", { name: "Evaluation datasets" });
    expect(await within(table).findByRole("row", { name: new RegExp(TABLE) })).toHaveTextContent("expected_response");
  });

  it("adds examples from an endpoint's agent runs with the expected answer edited", async () => {
    seedEndpoints();
    seedDataset(TABLE);
    db.current.effective[`table:${TABLE}:ann`] = [{ privilege: "MODIFY", sources: [] }];
    server.use(
      http.get(`${FAKE_AI_GATEWAY_URL}/api/1.0/ai/serving-endpoints/:name/traces`, () =>
        HttpResponse.json({
          traces: [
            { trace_id: TRACE, root_span: "invoke_agent support", start_time_us: US, duration_ms: 900, span_count: 4, error_count: 0, principal: "bob" },
            { trace_id: "f".repeat(32), root_span: "chat support", start_time_us: US, duration_ms: 90, span_count: 1, error_count: 0, principal: "bob" },
          ],
        }),
      ),
      http.get(`${FAKE_AI_GATEWAY_URL}/api/1.0/ai/serving-endpoints/:name/traces/:id`, ({ params }) =>
        HttpResponse.json({
          trace_id: params.id,
          spans: [{ trace_id: params.id, span_id: "r", name: "respond support", start_time_us: US, end_time_us: US + 1, attributes: { "lake.agent.request": "Where is order 7?", "lake.agent.response": "Shipped." } }],
        }),
      ),
    );
    const { user } = renderWithProviders(<EvaluationPage />, { url: "/w/default/evaluation" });
    await waitFor(() => expect(screen.getByRole("button", { name: `Add examples to ${TABLE}` })).toBeEnabled());
    await user.click(screen.getByRole("button", { name: `Add examples to ${TABLE}` }));
    const panel = await screen.findByRole("dialog", { name: "Add examples from traces" });
    const runs = await within(panel).findByRole("table", { name: "Agent runs" });
    // Only agent runs are offered.
    expect(await within(runs).findAllByRole("checkbox")).toHaveLength(2);
    expect(within(runs).queryByText("chat support")).not.toBeInTheDocument();
    await user.click(within(runs).getAllByRole("checkbox")[1]!);
    const expected = await within(panel).findByLabelText(`Expected answer for ${TRACE}`);
    expect(expected).toHaveValue("Shipped.");
    await user.clear(expected);
    await user.type(expected, "Order 7 shipped on Monday.");
    await user.click(within(panel).getByRole("button", { name: "Append 1 example" }));
    await waitFor(() => expect(agents.current.appended).toHaveLength(1));
    expect(agents.current.appended[0]).toEqual({ table: TABLE, rows: [{ request: "Where is order 7?", expected_response: "Order 7 shipped on Monday.", source_trace_id: TRACE }] });
  });

  it("gates adding examples on MODIFY and unregistering on being the creator", async () => {
    seedDataset(TABLE, { created_by: "carol" });
    db.current.effective[`table:${TABLE}:ann`] = [];
    renderWithProviders(<EvaluationPage />, { url: "/w/default/evaluation" });
    // Disabled as "checking" first, then with the missing privilege once the effective permissions answer.
    expect(await screen.findByText(`Needs MODIFY on ${TABLE}.`)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: `Add examples to ${TABLE}` })).toBeDisabled();
    expect(screen.getByRole("button", { name: `Unregister ${TABLE}` })).toBeDisabled();
  });

  it("starts a run: an LLM judge needs a judge endpoint, assertions take their settings", async () => {
    seedEndpoints();
    const dataset = seedDataset(TABLE);
    const { user } = renderWithProviders(<EvaluationPage />, { url: "/w/default/evaluation?tab=runs" });
    await user.click(await screen.findByRole("button", { name: "New run" }));
    const panel = await screen.findByRole("dialog", { name: "New evaluation run" });
    await pick(user, panel, "Dataset", TABLE);
    await pick(user, panel, "Candidate endpoint", "support");
    await user.click(within(panel).getByRole("button", { name: "Add scorer" }));
    await pick(user, panel, "Scorer 2 type", "Contains");
    await user.click(within(panel).getByRole("button", { name: "Start run" }));
    expect(within(panel).getByText("LLM judges need a judge endpoint.")).toBeInTheDocument();
    expect(within(panel).getByText("Enter the text to look for.")).toBeInTheDocument();

    await pick(user, panel, "Judge endpoint", "judge-chat");
    await user.type(within(panel).getByLabelText("Scorer 2 text"), "refund");
    await user.type(within(panel).getByLabelText(/^Label/), "v2 baseline");
    await user.click(within(panel).getByRole("button", { name: "Start run" }));
    await waitFor(() => expect(agents.current.createdRuns).toHaveLength(1));
    expect(agents.current.createdRuns[0]).toEqual({
      dataset_id: dataset.id,
      candidate_endpoint: "support",
      judge_endpoint: "judge-chat",
      scorers: [
        { type: "correctness", name: "correctness" },
        { type: "contains", name: "contains", value: "refund" },
      ],
      label: "v2 baseline",
      max_rows: 500,
      compute_id: null,
    });
    // The new run opens in the slide-over.
    expect(currentUrl().searchParams.get("drawer")).toMatch(/^run:/);
    expect(await screen.findByRole("dialog", { name: "Evaluation run" })).toHaveTextContent("Counts arrive when the run succeeds");
  });

  it("shows a run's per-scorer counts, results table and job in the slide-over", async () => {
    const dataset = seedDataset(TABLE);
    const run = seedRun(dataset, { label: "v1", results: [{ scorer: "correctness", passed: 8, failed: 2, skipped: 1 }], rows: 11 });
    const { user } = renderWithProviders(<EvaluationPage />, { url: "/w/default/evaluation?tab=runs" });
    await user.click(await screen.findByRole("row", { name: /v1/ }));
    const detail = await screen.findByRole("dialog", { name: "Evaluation run" });
    const counts = await within(detail).findByRole("table", { name: "Scorer counts" });
    expect(within(counts).getByRole("row", { name: /correctness/ })).toHaveTextContent("80%");
    expect(detail).toHaveTextContent(run.results_table);
    expect(within(detail).getByRole("link", { name: run.job_id })).toHaveAttribute("href", `/w/default/jobs/${run.job_id}`);
  });

  it("compares runs of one dataset per scorer", async () => {
    const dataset = seedDataset(TABLE);
    seedRun(dataset, { label: "v1", created_at: 10, results: [{ scorer: "correctness", passed: 6, failed: 4, skipped: 0 }] });
    seedRun(dataset, { label: "v2", created_at: 20, results: [{ scorer: "correctness", passed: 9, failed: 1, skipped: 3 }, { scorer: "latency", passed: 5, failed: 0, skipped: 0 }] });
    seedRun(dataset, { label: "v3", created_at: 30, state: "running" });
    renderWithProviders(<EvaluationPage />, { url: "/w/default/evaluation?tab=compare" });
    const matrix = await screen.findByRole("table", { name: "Comparison matrix" });
    const correctness = await within(matrix).findByRole("row", { name: /^correctness/ });
    const headers = within(matrix).getAllByRole("columnheader").map((h) => h.textContent);
    expect(headers).toEqual(["Scorer", expect.stringContaining("v1"), expect.stringContaining("v2")]);
    expect(correctness).toHaveTextContent("60%6/10");
    expect(correctness).toHaveTextContent("90%9/10, 3 skipped");
    expect(within(matrix).getByRole("row", { name: /^latency/ })).toHaveTextContent("not scored");
    expect(screen.getByText("1 run not finished yet or without counts.")).toBeInTheDocument();
  });
});

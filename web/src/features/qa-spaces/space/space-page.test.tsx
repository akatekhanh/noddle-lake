import { screen, within } from "@testing-library/react";
import { ai, seedServingEndpoint } from "@/test/msw/fake-ai";
import { computeState } from "@/test/msw/fake-compute";
import { caller } from "@/test/msw/fake-metastore";
import { seedWarehouse, warehouseState } from "@/test/msw/fake-warehouse";
import { server } from "@/test/msw/server";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import type { QaEvent } from "../events";
import { fakeQaHandlers, qaStore, resetQa, seedSpace } from "../testing/fake-qa";
import { SpacePage } from "./space-page";

const MSG = "00000000-0000-4000-8000-00000000bbbb";

function trustedAnswer(warehouse: string): QaEvent[] {
  return [
    { type: "status", data: { state: "matching" } },
    { type: "context", data: { endpoint: null, grounded: [], grounding: "trusted" } },
    { type: "sql", data: { sql: "SELECT id, region FROM sales.core.orders WHERE day >= :since", trusted: true, trusted_question: "orders by region", parameters: [{ name: "since", type: "date", default: "2026-01-01" }], tables_used: ["sales.core.orders"] } },
    { type: "result", data: { fetch: "browser", warehouse_id: warehouse, max_rows: 100 } },
    { type: "chart", data: { type: "bar", x: "region", y: "id" } },
    { type: "done", data: { message_id: MSG, status: "answered", explanation: "Orders per region." } },
  ];
}

function setup(level: "CAN_VIEW" | "CAN_RUN" | "CAN_EDIT") {
  const wh = seedWarehouse();
  computeState().acls[wh.id]!.push({ principal: "bob", privileges: ["CAN_USE"] });
  seedServingEndpoint("chat-default");
  ai.current.levels["bob:chat-default"] = "CAN_QUERY";
  const space = seedSpace({ title: "Sales", warehouse_id: wh.id, sample_questions: ["Orders by region?"], instructions: "Revenue is in EUR." }, { acl: { bob: level } });
  caller.principal = "bob";
  return { space, wh };
}

describe("SpacePage", () => {
  beforeEach(() => {
    resetQa();
    server.use(...fakeQaHandlers);
  });

  it("asks a sample question, streams a trusted answer and runs its SQL in the browser as the asker", async () => {
    const { space, wh } = setup("CAN_RUN");
    qaStore.script = trustedAnswer(wh.id);
    const { user } = renderWithProviders(<SpacePage id={space.id} />, { url: `/w/default/qa/${space.id}`, principal: "bob" });

    expect(await screen.findByRole("heading", { name: "Sales" })).toBeInTheDocument();
    // CAN_RUN sees no curator tabs and cannot share or delete.
    expect(screen.queryByRole("tab", { name: "Benchmarks" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Share" })).toBeDisabled();

    await user.click(await screen.findByRole("button", { name: "Orders by region?" }));
    const answer = await screen.findByRole("article", { name: "Answer to Orders by region?" });
    expect(await within(answer).findByText("Trusted")).toBeInTheDocument();
    expect(within(answer).getByText("Orders per region.")).toBeInTheDocument();
    // The SQL is in a collapsed disclosure.
    expect(within(answer).getByText("SQL").closest("details")).not.toHaveAttribute("open");

    expect(await within(answer).findByRole("table", { name: "Result of Orders by region?" })).toBeInTheDocument();
    expect(within(answer).getByTestId("answer-chart")).toBeInTheDocument();
    const exec = warehouseState().executes.at(-1)!;
    expect(exec).toMatchObject({ warehouse_id: wh.id, row_limit: 100, parameters: [{ name: "since", value: "2026-01-01", type: "DATE" }] });
    expect(exec.statement).toContain(":since");

    expect(qaStore.asks).toEqual(["Orders by region?"]);
    await vi.waitFor(() => expect(currentUrl().searchParams.get("c")).toBe(qaStore.conversations[0]!.id));

    await user.click(within(answer).getByRole("button", { name: "Bad answer" }));
    await vi.waitFor(() => expect(qaStore.ratings).toEqual([{ messageId: MSG, rating: "down", comment: null }]));
  });

  it("shows a refusal from the gateway as a cue, not a raw error", async () => {
    const { space } = setup("CAN_RUN");
    qaStore.refuse = { status: 403, code: "PERMISSION_DENIED", message: "you need CAN_QUERY on the serving endpoint chat-default" };
    const { user } = renderWithProviders(<SpacePage id={space.id} />, { url: `/w/default/qa/${space.id}`, principal: "bob" });
    await user.type(await screen.findByRole("textbox", { name: "Question" }), "How many orders?{Enter}");
    const cue = await screen.findByRole("note");
    expect(within(cue).getByText("You cannot ask this space")).toBeInTheDocument();
    expect(within(cue).getByText(/CAN_QUERY on the serving endpoint chat-default/)).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("disables the question box with the reason below CAN_RUN", async () => {
    const { space } = setup("CAN_VIEW");
    renderWithProviders(<SpacePage id={space.id} />, { url: `/w/default/qa/${space.id}`, principal: "bob" });
    expect(await screen.findByRole("textbox", { name: "Question" })).toBeDisabled();
    expect(screen.getByText(/Asking needs CAN_RUN on this space/)).toBeInTheDocument();
  });

  it("lets a curator edit instructions and save the whole definition", async () => {
    const { space } = setup("CAN_EDIT");
    const { user } = renderWithProviders(<SpacePage id={space.id} />, { url: `/w/default/qa/${space.id}?tab=instructions`, principal: "bob" });
    const box = await screen.findByRole("textbox", { name: /^Instructions/ });
    expect(box).toHaveValue("Revenue is in EUR.");
    await user.type(box, " Fiscal year starts in April.");
    await user.click(screen.getByRole("button", { name: "Add trusted query" }));
    await user.type(screen.getByLabelText("Question"), "orders by region");
    await user.type(screen.getByLabelText(/^SQL/), "SELECT 1");
    await user.click(screen.getByRole("button", { name: "Save" }));
    await vi.waitFor(() => expect(qaStore.spaces[0]!.def.instructions).toBe("Revenue is in EUR. Fiscal year starts in April."));
    expect(qaStore.spaces[0]!.def).toMatchObject({ title: "Sales", sample_questions: ["Orders by region?"], trusted_queries: [{ question: "orders by region", sql: "SELECT 1", parameters: [] }] });
  });

  it("runs benchmarks as the curator and scores each result set", async () => {
    const { space } = setup("CAN_EDIT");
    qaStore.spaces[0]!.def.benchmarks = [
      { question: "Orders?", expected_sql: "SELECT id, region FROM sales.core.orders" },
      { question: "Refunds?", expected_sql: "SELECT 1" },
    ];
    qaStore.benchmarks = [
      { index: 0, question: "Orders?", expected_sql: "SELECT id, region FROM sales.core.orders", generated_sql: "SELECT region, id FROM sales.core.orders", trusted: false, parameters: [] },
      { index: 1, question: "Refunds?", expected_sql: "SELECT 1", generated_sql: null, trusted: false, parameters: [], error_message: "the model returned no SQL" },
    ];
    const { user } = renderWithProviders(<SpacePage id={space.id} />, { url: `/w/default/qa/${space.id}?tab=benchmarks`, principal: "bob" });
    await user.click(await screen.findByRole("button", { name: "Run benchmarks" }));
    const results = await screen.findByRole("list", { name: "Benchmark results" });
    const first = await within(results).findByRole("listitem", { name: "Benchmark 1 result" });
    expect(await within(first).findByText("Pass")).toBeInTheDocument();
    const second = within(results).getByRole("listitem", { name: "Benchmark 2 result" });
    expect(await within(second).findByText("No SQL was generated: the model returned no SQL")).toBeInTheDocument();
    expect(await screen.findByText("50%")).toBeInTheDocument();
    // Generated and expected SQL both ran through the query gateway; nothing was saved.
    expect(warehouseState().executes.map((e) => e.statement)).toEqual(["SELECT region, id FROM sales.core.orders", "SELECT id, region FROM sales.core.orders", "SELECT 1"]);
  });
});

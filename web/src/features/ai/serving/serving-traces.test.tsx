import { screen, waitFor, within } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import { ai, seedServingEndpoint } from "@/test/msw/fake-ai";
import { FAKE_AI_GATEWAY_URL } from "@/test/msw/fake-db";
import { server } from "@/test/msw/server";
import { currentUrl } from "@/test/navigation-mock";
import { renderWithProviders } from "@/test/render";
import { ServingDetail } from "./serving-detail";
import { otelSnippet } from "./traces-tab";

// The Traces tab: listServingEndpointTraces and getServingEndpointTrace on
// the AI gateway (data plane, data token), the span waterfall, and the
// refusals shown as cues.

const GATEWAY = `${FAKE_AI_GATEWAY_URL}/api/1.0/ai/serving-endpoints`;
const TRACE = "4bf92f3577b34da6a3ce929d0e0e4736";
const US = 1_765_000_000_000_000;
const ENABLED = { inference_table: { enabled: true, catalog: "main", schema: "ai", table_prefix: "chat" } };
const TABLES = { inference_tables: { payload_table: "main.ai.chat_payload", traces_table: "main.ai.chat_traces" } };

const SPANS = [
  {
    trace_id: TRACE,
    span_id: "a1",
    parent_span_id: null,
    name: "agent.run",
    kind: "INTERNAL",
    start_time_us: US,
    end_time_us: US + 400_000,
    status: "OK",
    attributes: {},
    events: [],
    service_name: "support-app",
    source: "client",
  },
  {
    trace_id: TRACE,
    span_id: "g1",
    parent_span_id: "a1",
    name: "chat gpt-4o-mini",
    kind: "SERVER",
    start_time_us: US + 50_000,
    end_time_us: US + 350_000,
    status: "ERROR",
    status_message: "upstream answered 503",
    attributes: { "gen_ai.request.model": "gpt-4o-mini", "gen_ai.usage.input_tokens": 42, "lake.served_entity": "backup", "lake.fallback_from": "primary", "http.response.status_code": 200 },
    events: [{ name: "fallback", time_unix_nano: "1", attributes: { from: "primary" } }],
    service_name: "ai-gateway",
    source: "gateway",
  },
];

type Seen = { url: URL; token: string | null };

function serveTraces(seen: Seen[] = []) {
  server.use(
    http.get(`${GATEWAY}/:name/traces`, ({ request }) => {
      seen.push({ url: new URL(request.url), token: request.headers.get("authorization") });
      return HttpResponse.json({
        traces: [{ trace_id: TRACE, root_span: "agent.run", start_time_us: US, duration_ms: 400, span_count: 2, error_count: 1, principal: "ann", sources: ["client", "gateway"] }],
      });
    }),
    http.get(`${GATEWAY}/:name/traces/:id`, ({ params }) => HttpResponse.json({ trace_id: params.id, spans: SPANS })),
  );
  return seen;
}

describe("Traces tab", () => {
  it("lists traces with the data token, filters by window and errors, and opens a span waterfall", async () => {
    seedServingEndpoint("chat", TABLES, ENABLED);
    const seen = serveTraces();
    const { user } = renderWithProviders(<ServingDetail name="chat" />, { url: "/w/default/serving/chat?tab=traces" });
    const table = await screen.findByRole("table", { name: "Traces" });
    const row = await within(table).findByRole("row", { name: /agent\.run/ });
    expect(row).toHaveTextContent("400 ms");
    expect(row).toHaveTextContent("client");
    expect(row).toHaveTextContent("gateway");
    expect(seen[0]!.token).toMatch(/^Bearer token-/);
    const first = seen[0]!.url.searchParams;
    expect(Number(first.get("end_time")) - Number(first.get("start_time"))).toBe(86_400_000);
    expect(first.get("max_results")).toBe("200");
    expect(first.get("errors_only")).toBeNull();

    await user.click(screen.getByRole("combobox", { name: "Time window" }));
    await user.click(await screen.findByRole("option", { name: "Last hour" }));
    await user.click(screen.getByLabelText("Errors only"));
    await waitFor(() => {
      const last = seen.at(-1)!.url.searchParams;
      expect(Number(last.get("end_time")) - Number(last.get("start_time"))).toBe(3_600_000);
      expect(last.get("errors_only")).toBe("true");
    });

    await user.click(await within(screen.getByRole("table", { name: "Traces" })).findByText("agent.run"));
    await waitFor(() => expect(currentUrl().searchParams.get("drawer")).toBe(`trace:${TRACE}`));
    const panel = await screen.findByRole("dialog", { name: `Trace ${TRACE.slice(0, 12)}` });
    const waterfall = await within(panel).findByRole("list", { name: "Span waterfall" });
    const spans = within(waterfall).getAllByRole("button");
    expect(spans.map((b) => b.getAttribute("aria-label"))).toEqual(["agent.run, 400 ms", "chat gpt-4o-mini, 300 ms, error"]);

    // The root span is selected first; selecting the gateway span shows its attributes and events.
    expect(within(panel).getByRole("region", { name: "Span details" })).toHaveTextContent("agent.run");
    await user.click(spans[1]!);
    const details = within(panel).getByRole("region", { name: "Span details" });
    expect(details).toHaveTextContent("upstream answered 503");
    const attributes = within(details).getByLabelText("Span attributes");
    expect(within(attributes).getAllByRole("term").map((t) => t.textContent)).toEqual([
      "gen_ai.request.model",
      "gen_ai.usage.input_tokens",
      "lake.fallback_from",
      "lake.served_entity",
      "http.response.status_code",
    ]);
    expect(attributes).toHaveTextContent("gpt-4o-mini");
    expect(within(details).getByLabelText("Span events")).toHaveTextContent("fallback");
    expect(within(details).getByLabelText("Span events")).toHaveTextContent("from=primary");
  });

  it("says traces are off and points to Inference table when the endpoint has none enabled", async () => {
    seedServingEndpoint("chat", {}, { inference_table: null });
    ai.current.levels["ann:chat"] = "CAN_QUERY";
    const { user } = renderWithProviders(<ServingDetail name="chat" />, { url: "/w/default/serving/chat?tab=traces" });
    expect(await screen.findByText("Traces are off for this endpoint")).toBeInTheDocument();
    expect(screen.getByText(/Someone with CAN_MANAGE on this endpoint can enable them in Inference table/)).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Open Inference table" }));
    await waitFor(() => expect(currentUrl().searchParams.get("tab")).toBe("inference"));
  });

  it("treats FAILED_PRECONDITION from the gateway the same way", async () => {
    seedServingEndpoint("chat", TABLES, ENABLED);
    server.use(
      http.get(`${GATEWAY}/:name/traces`, () => HttpResponse.json({ error_code: "FAILED_PRECONDITION", message: "no inference table" }, { status: 400 })),
    );
    renderWithProviders(<ServingDetail name="chat" />, { url: "/w/default/serving/chat?tab=traces" });
    expect(await screen.findByText("Traces are off for this endpoint")).toBeInTheDocument();
    expect(screen.queryByText("no inference table")).not.toBeInTheDocument();
  });

  it("shows a missing SELECT on the traces table as an access cue, not a raw error", async () => {
    seedServingEndpoint("chat", { ...TABLES, creator: "carol" }, ENABLED);
    ai.current.levels["ann:chat"] = "CAN_VIEW";
    server.use(
      http.get(`${GATEWAY}/:name/traces`, () => HttpResponse.json({ error_code: "PERMISSION_DENIED", message: "PERMISSION_DENIED: SELECT on main.ai.chat_traces" }, { status: 403 })),
    );
    renderWithProviders(<ServingDetail name="chat" />, { url: "/w/default/serving/chat?tab=traces" });
    expect(await screen.findByText("You don't have SELECT on main.ai.chat_traces")).toBeInTheDocument();
    expect(screen.getByText(/Ask its owner \(carol/)).toBeInTheDocument();
    expect(screen.queryByText("Permission denied")).not.toBeInTheDocument();
  });

  it("shows how to send spans with OpenTelemetry, with a placeholder token only", async () => {
    seedServingEndpoint("chat", TABLES, ENABLED);
    serveTraces();
    renderWithProviders(<ServingDetail name="chat" />, { url: "/w/default/serving/chat?tab=traces" });
    const snippet = await screen.findByLabelText("OpenTelemetry exporter settings");
    await waitFor(() => expect(snippet).toHaveTextContent(`OTEL_EXPORTER_OTLP_TRACES_ENDPOINT=${FAKE_AI_GATEWAY_URL}/api/1.0/ai/serving-endpoints/chat/traces`));
    expect(snippet).toHaveTextContent("OTEL_EXPORTER_OTLP_TRACES_PROTOCOL=http/json");
    expect(snippet).toHaveTextContent("OTEL_EXPORTER_OTLP_TRACES_HEADERS=Authorization=Bearer <your-token>");
    expect(otelSnippet("http://gw/x")).not.toMatch(/token-\d|sk-/);
  });
});

import type { QaMessage } from "./api";
import { endAnswer, mergeAnswers, parseQaEvents, reduceAnswer, startAnswer, type Answer, type QaEvent } from "./events";

const MSG = "00000000-0000-4000-8000-00000000aaaa";

function stream(events: QaEvent[]): string {
  return events.map((e) => `event: ${e.type}\ndata: ${JSON.stringify(e.data)}\n\n`).join("");
}

function fold(events: QaEvent[]): Answer {
  return events.reduce(reduceAnswer, startAnswer("local-0", "Revenue by region?"));
}

describe("parseQaEvents", () => {
  it("parses named events across chunk boundaries and skips unknown or malformed ones", () => {
    const text = stream([{ type: "status", data: { state: "matching" } }]) + "event: ping\ndata: {}\n\nevent: sql\ndata: {not json\n\nevent: chart\ndata: {\"type\":\"bar\"";
    const first = parseQaEvents(text);
    expect(first.events).toEqual([{ type: "status", data: { state: "matching" } }]);
    const second = parseQaEvents(`${first.rest},"x":"region","y":"n"}\r\n\r\n`);
    expect(second.events).toEqual([{ type: "chart", data: { type: "bar", x: "region", y: "n" } }]);
    expect(second.rest).toBe("");
  });
});

describe("reduceAnswer", () => {
  it("builds a trusted answer: no endpoint, trusted SQL with parameters, browser fetch, chart, done", () => {
    const events: QaEvent[] = [
      { type: "status", data: { state: "matching" } },
      { type: "context", data: { endpoint: null, grounded: [], grounding: "trusted" } },
      { type: "sql", data: { sql: "SELECT region, sum(n) AS n FROM s.p.orders WHERE day >= :since GROUP BY 1", trusted: true, trusted_question: "revenue by region", parameters: [{ name: "since", type: "date", default: "2026-01-01" }], tables_used: ["s.p.orders"] } },
      { type: "result", data: { fetch: "browser", warehouse_id: "wh-1", max_rows: 500 } },
      { type: "chart", data: { type: "bar", x: "region", y: "n" } },
      { type: "done", data: { message_id: MSG, status: "answered", explanation: "From the trusted query." } },
    ];
    const a = parseQaEvents(stream(events)).events.reduce(reduceAnswer, startAnswer("local-0", "Revenue by region?"));
    expect(a).toMatchObject({
      streaming: false,
      trusted: true,
      trustedQuestion: "revenue by region",
      parameters: [{ name: "since", type: "date", default: "2026-01-01" }],
      tablesUsed: ["s.p.orders"],
      fetch: { warehouseId: "wh-1", maxRows: 500 },
      chart: { type: "bar", x: "region", y: "n" },
      messageId: MSG,
      status: "answered",
      explanation: "From the trusted query.",
      error: null,
      autoRun: true,
    });
    expect(a.context?.grounding).toBe("trusted");
  });

  it("builds a model answer that is not trusted and keeps the latest status while streaming", () => {
    const partial = fold([
      { type: "status", data: { state: "grounding" } },
      { type: "context", data: { endpoint: "chat-default", grounded: ["s.p.orders"], grounding: "partial" } },
      { type: "status", data: { state: "generating" } },
      { type: "sql", data: { sql: "SELECT 1", trusted: false, parameters: [], tables_used: [] } },
    ]);
    expect(partial).toMatchObject({ streaming: true, state: "generating", trusted: false, trustedQuestion: null, sql: "SELECT 1" });
    expect(partial.context).toEqual({ endpoint: "chat-default", grounded: ["s.p.orders"], grounding: "partial" });
    const done = reduceAnswer(partial, { type: "done", data: { message_id: MSG, status: "no_sql" } });
    expect(done).toMatchObject({ streaming: false, state: null, status: "no_sql", explanation: null });
  });

  it("ends the answer as failed on an error mid-stream, keeping what came before", () => {
    const a = fold([
      { type: "status", data: { state: "generating" } },
      { type: "sql", data: { sql: "SELECT 1", trusted: false, parameters: [], tables_used: [] } },
      { type: "error", data: { error_code: "RESOURCE_EXHAUSTED", message: "The endpoint's rate limit is used up." } },
    ]);
    expect(a).toMatchObject({ streaming: false, state: null, status: "failed", sql: "SELECT 1", error: { error_code: "RESOURCE_EXHAUSTED" } });
    // A done after the error keeps it failed.
    expect(reduceAnswer(a, { type: "done", data: { message_id: MSG, status: "answered" } }).status).toBe("failed");
  });

  it("fails a stream that ends without done", () => {
    const a = endAnswer(fold([{ type: "status", data: { state: "matching" } }]));
    expect(a).toMatchObject({ streaming: false, status: "failed", error: { error_code: "TEMPORARILY_UNAVAILABLE" } });
    const finished = fold([{ type: "done", data: { message_id: MSG, status: "answered" } }]);
    expect(endAnswer(finished)).toBe(finished);
  });
});

describe("mergeAnswers", () => {
  const stored = (id: string, question: string): QaMessage => ({ id, question, status: "answered", sql: "SELECT 1", trusted: false, parameters: [], tables_used: [], created_at: 0 });

  it("shows stored messages first, replaced by their live copy, without running them", () => {
    const live = { ...fold([{ type: "done", data: { message_id: MSG, status: "answered" } }]) };
    const merged = mergeAnswers([stored("m1", "First?"), stored(MSG, "Revenue by region?")], [live], { warehouseId: "wh", maxRows: 1000 });
    expect(merged.map((a) => a.key)).toEqual(["m1", "local-0"]);
    expect(merged[0]).toMatchObject({ autoRun: false, fetch: { warehouseId: "wh", maxRows: 1000 } });
  });
});

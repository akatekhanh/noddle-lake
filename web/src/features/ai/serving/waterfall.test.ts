import { attributeText, formatSpanDuration, layoutWaterfall, MIN_BAR_PCT, sortedAttributes, type WaterfallInput } from "./waterfall";

const T = 1_765_000_000_000_000; // epoch microseconds

function span(id: string, parent: string | null, startMs: number, endMs: number, status: WaterfallInput["status"] = "OK"): WaterfallInput {
  return { span_id: id, parent_span_id: parent, name: id, start_time_us: T + startMs * 1000, end_time_us: T + endMs * 1000, status };
}

describe("layoutWaterfall", () => {
  it("orders spans depth first with children by start time, and places bars by offset over the trace length", () => {
    const spans = [
      span("tool", "llm", 50, 70),
      span("root", null, 0, 200),
      span("llm", "root", 10, 110),
      span("retry", "root", 120, 200, "ERROR"),
      span("embed", "llm", 20, 40),
    ];
    const { rows, startUs, totalMs } = layoutWaterfall(spans);
    expect(startUs).toBe(T);
    expect(totalMs).toBe(200);
    expect(rows.map((r) => [r.span.span_id, r.depth])).toEqual([
      ["root", 0],
      ["llm", 1],
      ["embed", 2],
      ["tool", 2],
      ["retry", 1],
    ]);
    const llm = rows[1]!;
    expect(llm.offsetPct).toBe(5);
    expect(llm.widthPct).toBe(50);
    expect(llm.durationMs).toBe(100);
    expect(llm.startMs).toBe(10);
    expect(llm.childCount).toBe(2);
    expect(rows[0]).toMatchObject({ offsetPct: 0, widthPct: 100, error: false });
    expect(rows[4]).toMatchObject({ offsetPct: 60, widthPct: 40, error: true });
  });

  it("puts orphans (parent not in the trace) and parent cycles at the root, and shows a repeated span once", () => {
    const spans = [
      span("client", "missing-parent", 0, 100),
      span("gw", "client", 10, 90),
      span("x", "y", 30, 40),
      span("y", "x", 20, 50),
      span("self", "self", 60, 70),
      span("gw", "client", 10, 90),
    ];
    const rows = layoutWaterfall(spans).rows;
    expect(rows.map((r) => [r.span.span_id, r.depth])).toEqual([
      ["client", 0],
      ["gw", 1],
      ["self", 0],
      ["y", 0],
      ["x", 1],
    ]);
  });

  it("keeps very short spans visible and inside the track, and handles a zero-length or empty trace", () => {
    const rows = layoutWaterfall([span("root", null, 0, 1000), span("blip", "root", 1000, 1000)]).rows;
    expect(rows[1]!.widthPct).toBe(MIN_BAR_PCT);
    expect(rows[1]!.offsetPct).toBe(100 - MIN_BAR_PCT);
    const instant = layoutWaterfall([span("a", null, 5, 5)]);
    expect(instant.totalMs).toBe(0);
    expect(instant.rows[0]).toMatchObject({ offsetPct: 0, widthPct: 100, durationMs: 0 });
    expect(layoutWaterfall([])).toEqual({ rows: [], startUs: 0, totalMs: 0 });
  });

  it("treats a span that ends before it starts as zero length", () => {
    const rows = layoutWaterfall([span("root", null, 0, 100), { ...span("odd", "root", 50, 40) }]).rows;
    expect(rows[1]).toMatchObject({ durationMs: 0, widthPct: MIN_BAR_PCT, offsetPct: 50 });
  });
});

describe("span details", () => {
  it("formats durations below a second finely", () => {
    expect(formatSpanDuration(0.4234)).toBe("0.42 ms");
    expect(formatSpanDuration(8.46)).toBe("8.5 ms");
    expect(formatSpanDuration(120.4)).toBe("120 ms");
    expect(formatSpanDuration(1250)).toBe("1.25 s");
    expect(formatSpanDuration(90_000)).toBe("1.5 min");
    expect(formatSpanDuration(-1)).toBe("-");
  });

  it("lists gen_ai and lake attributes first, values as text", () => {
    expect(
      sortedAttributes({ "http.response.status_code": 200, "lake.served_entity": "b", "gen_ai.usage.output_tokens": 12, "gen_ai.request.model": "gpt-4o-mini", tags: ["x"] }),
    ).toEqual([
      ["gen_ai.request.model", "gpt-4o-mini"],
      ["gen_ai.usage.output_tokens", "12"],
      ["lake.served_entity", "b"],
      ["http.response.status_code", "200"],
      ["tags", '["x"]'],
    ]);
    expect(attributeText(undefined)).toBe("");
    expect(attributeText(null)).toBe("null");
    expect(sortedAttributes(undefined)).toEqual([]);
  });
});

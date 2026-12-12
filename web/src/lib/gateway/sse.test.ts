import { parseSseChunk } from "./sse";

describe("parseSseChunk", () => {
  it("parses complete events, keeps the incomplete tail and stops at [DONE]", () => {
    const first = parseSseChunk('data: {"choices":[{"delta":{"content":"Hel"}}]}\n\ndata: {"choices":[{"delta":{"content":"lo"}}]}\n\ndata: {"cho');
    expect(first.events.map((e) => e.choices?.[0]?.delta?.content)).toEqual(["Hel", "lo"]);
    expect(first.rest).toBe('data: {"cho');
    expect(first.finished).toBe(false);

    const second = parseSseChunk(`${first.rest}ices":[],"usage":{"prompt_tokens":3,"completion_tokens":2}}\r\n\r\n: keep-alive\n\ndata: [DONE]\n\n`);
    expect(second.events).toEqual([{ choices: [], usage: { prompt_tokens: 3, completion_tokens: 2 } }]);
    expect(second.finished).toBe(true);
  });

  it("skips malformed events", () => {
    expect(parseSseChunk("data: {not json\n\ndata: {}\n\n").events).toEqual([{}]);
  });
});

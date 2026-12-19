import { parseAgentSse } from "@/lib/gateway/ai-agents";
import { agentEntities, chatModelEndpoints } from "./agent-endpoints";
import { agentDraft, hasAgentErrors, newTool, refError, toAgentConfig, validateAgent, type AgentDraft } from "./agent-form";
import { agentExchange, traceSteps } from "./agent-trace";
import { mergeStep } from "./use-agent-chat";

function draft(change: Partial<AgentDraft> = {}): AgentDraft {
  return { ...agentDraft(), chatEndpoint: "gpt-chat", ...change };
}

describe("agent form", () => {
  it("accepts a minimal agent and sends its definition", () => {
    const d = draft({ systemPrompt: "Be brief.", tools: [{ ...newTool("uc_function"), ref: " main.sales.lookup_order ", description: "Finds an order" }], temperature: "0.2" });
    expect(hasAgentErrors(validateAgent(d))).toBe(false);
    expect(toAgentConfig(d)).toEqual({
      chat_endpoint: "gpt-chat",
      system_prompt: "Be brief.",
      tools: [{ type: "uc_function", ref: "main.sales.lookup_order", description: "Finds an order" }],
      max_steps: 8,
      temperature: 0.2,
      warehouse_id: null,
    });
  });

  it("requires a chat endpoint and keeps max steps within 1-20 and temperature within 0-2", () => {
    expect(validateAgent(draft({ chatEndpoint: "" })).chatEndpoint).toBeTruthy();
    expect(validateAgent(draft({ maxSteps: "0" })).maxSteps).toBe("A whole number from 1 to 20.");
    expect(validateAgent(draft({ maxSteps: "21" })).maxSteps).toBeTruthy();
    expect(validateAgent(draft({ maxSteps: "2.5" })).maxSteps).toBeTruthy();
    expect(validateAgent(draft({ maxSteps: "20" })).maxSteps).toBeUndefined();
    expect(validateAgent(draft({ temperature: "2.5" })).temperature).toBeTruthy();
    expect(validateAgent(draft({ temperature: "" })).temperature).toBeUndefined();
    expect(toAgentConfig(draft({ temperature: "" })).temperature).toBeNull();
  });

  it("checks the shape of each tool reference per type and refuses duplicates", () => {
    expect(refError("uc_function", "main.sales")).toMatch(/catalog\.schema\.function/);
    expect(refError("vector_search", "main.docs.idx")).toBeUndefined();
    expect(refError("mcp", "functions/main/sales")).toBeUndefined();
    expect(refError("mcp", "sql")).toBeUndefined();
    expect(refError("mcp", "qa-spaces/abc")).toBeUndefined();
    expect(refError("mcp", "https://example.test/mcp")).toBeTruthy();
    expect(refError("qa_space", "")).toBe("Enter the tool's reference.");
    const a = { ...newTool("vector_search"), ref: "main.docs.idx" };
    const b = { ...newTool("vector_search"), ref: "main.docs.idx" };
    const errors = validateAgent(draft({ tools: [a, b] }));
    expect(errors.tools[a.key]).toBeUndefined();
    expect(errors.tools[b.key]?.ref).toBe("This tool is listed already.");
  });

  it("starts the next version from an existing definition", () => {
    const d = agentDraft({ chat_endpoint: "c", system_prompt: "p", tools: [{ type: "mcp", ref: "sql" }], max_steps: 4, temperature: 0, warehouse_id: null });
    expect(d).toMatchObject({ chatEndpoint: "c", systemPrompt: "p", maxSteps: "4", temperature: "0", warehouseId: "" });
    expect(d.tools[0]).toMatchObject({ type: "mcp", ref: "sql", description: "" });
  });
});

describe("agent stream", () => {
  it("parses named step and completion events across chunk boundaries until [DONE]", () => {
    const first = parseAgentSse('event: step\ndata: {"index":0,"type":"model"}\n\nevent: step\ndata: {"ind');
    expect(first.events).toEqual([{ event: "step", data: '{"index":0,"type":"model"}' }]);
    expect(first.finished).toBe(false);
    const second = parseAgentSse(`${first.rest}ex":1}\n\nevent: completion\ndata: {"choices":[]}\n\ndata: [DONE]\n\nignored`);
    expect(second.events.map((e) => e.event)).toEqual(["step", "completion"]);
    expect(second.finished).toBe(true);
    expect(second.rest).toBe("");
  });

  it("keeps steps in order and replaces a step reported twice", () => {
    const step = (index: number, status: "ok" | "error" = "ok") => ({ index, type: "tool" as const, name: "t", status, duration_ms: 1 });
    expect(mergeStep(mergeStep(mergeStep([], step(1)), step(0)), step(1, "error")).map((s) => [s.index, s.status])).toEqual([
      [0, "ok"],
      [1, "error"],
    ]);
  });
});

describe("agent endpoints and traces", () => {
  const endpoint = (entities: object[]) => ({ id: "1", name: "e", state: "READY" as const, creator: "ann", created_at: 0, config: { served_entities: entities } }) as never;
  const versions = [
    { model_name: "main.ml.bot", version: 1, status: "READY" as const, kind: "model" as const },
    { model_name: "main.ml.bot", version: 2, status: "READY" as const, kind: "agent" as const, agent: { chat_endpoint: "c", max_steps: 8 } },
  ];

  it("finds agent versions by number, alias or the newest", () => {
    expect(agentEntities(endpoint([{ name: "a", entity_name: "main.ml.bot" }]), () => versions)).toHaveLength(1);
    expect(agentEntities(endpoint([{ name: "a", entity_name: "main.ml.bot", entity_version: "1" }]), () => versions)).toHaveLength(0);
    expect(agentEntities(endpoint([{ name: "a", entity_name: "main.ml.bot", entity_version: "prod" }]), () => versions, () => [{ alias_name: "prod", version_num: 2 }])).toHaveLength(1);
    expect(agentEntities(endpoint([{ name: "a", entity_name: "openai", external_model: { provider_model: "x", task: "chat" } }]), () => versions)).toHaveLength(0);
    expect(chatModelEndpoints([endpoint([{ name: "a", entity_name: "openai", external_model: { provider_model: "x", task: "chat" } }])])).toHaveLength(1);
  });

  it("reads the question and the answer from the respond span and the steps in order", () => {
    const span = (span_id: string, name: string, attributes: Record<string, unknown>, start = 0) => ({ trace_id: "t", span_id, name, start_time_us: start, end_time_us: start + 2000, attributes });
    const spans = [
      span("r", "invoke_agent support", {}),
      span("t1", "execute_tool main.sales.lookup", { "gen_ai.tool.name": "main.sales.lookup", "lake.agent.step": 1, "lake.tool.is_error": true }, 10),
      span("m1", "chat gpt-chat", { "lake.agent.step": 0 }, 5),
      span("x", "respond support", { "lake.agent.request": "Where is order 7?", "lake.agent.response": "Shipped.", "lake.agent.finish_reason": "stop" }, 20),
    ];
    expect(agentExchange(spans)).toEqual({ request: "Where is order 7?", response: "Shipped.", finishReason: "stop" });
    expect(traceSteps(spans).map((s) => [s.type, s.name, s.error, s.durationMs])).toEqual([
      ["model", "gpt-chat", false, 2],
      ["tool", "main.sales.lookup", true, 2],
    ]);
  });
});

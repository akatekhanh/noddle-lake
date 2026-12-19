import type { ServingEndpoint } from "@/lib/api/endpoints/ai";
import { parseAssistantEvents } from "./assistant-client";
import { assistantBlock, lineDiff, parseInput, segments, slashSuggestions } from "./assistant-model";
import { chatHistory, type AssistantTurn } from "./use-assistant";
import { isToggleKey } from "./use-sql-assistant";

const endpoint = (name: string, caller_level: ServingEndpoint["caller_level"]) => ({ name, caller_level }) as ServingEndpoint;

describe("SQL assistant model", () => {
  it("reads slash commands and suggests them while typed", () => {
    expect(parseInput("/fix")).toEqual({ mode: "fix", rest: "" });
    expect(parseInput("  /Generate top 10 customers ")).toEqual({ mode: "generate", rest: "top 10 customers" });
    expect(parseInput("/explainer please")).toEqual({ mode: "chat", rest: "/explainer please" });
    expect(parseInput("why is this slow?")).toEqual({ mode: "chat", rest: "why is this slow?" });
    expect(slashSuggestions("/").map((c) => c.name)).toEqual(["fix", "explain", "optimize", "generate"]);
    expect(slashSuggestions("/ex").map((c) => c.name)).toEqual(["explain"]);
    expect(slashSuggestions("/fix it")).toEqual([]);
  });

  it("splits an answer into text and SQL blocks, while it streams too", () => {
    expect(segments("Try this:\n```sql\nselect 1\n```\nDone.")).toEqual([
      { kind: "text", text: "Try this:" },
      { kind: "sql", text: "select 1", closed: true },
      { kind: "text", text: "Done." },
    ]);
    expect(segments("Here:\n```sql\nselect")).toEqual([
      { kind: "text", text: "Here:" },
      { kind: "sql", text: "select", closed: false },
    ]);
    expect(segments("```python\nprint(1)\n```")).toEqual([{ kind: "text", text: "```python\nprint(1)\n```" }]);
  });

  it("diffs lines for the replace preview", () => {
    expect(lineDiff("select a\nfrom t\nwhere x", "select a, b\nfrom t")).toEqual([
      { kind: "added", text: "select a, b" },
      { kind: "removed", text: "select a" },
      { kind: "same", text: "from t" },
      { kind: "removed", text: "where x" },
    ]);
  });

  it("says why the assistant is disabled", () => {
    expect(assistantBlock({ aiEnabled: false, chatEndpoint: "chat", endpoints: [] })).toMatch(/AI platform/);
    expect(assistantBlock({ aiEnabled: true, chatEndpoint: null, endpoints: [] })).toMatch(/no chat default endpoint/);
    expect(assistantBlock({ aiEnabled: true, chatEndpoint: "chat", endpoints: [endpoint("chat", "CAN_VIEW")] })).toMatch(/Needs CAN_QUERY on the serving endpoint chat/);
    expect(assistantBlock({ aiEnabled: true, chatEndpoint: "chat", endpoints: [] })).toMatch(/Needs CAN_QUERY/);
    expect(assistantBlock({ aiEnabled: true, chatEndpoint: "chat", endpoints: [endpoint("chat", "CAN_QUERY")] })).toBeNull();
  });

  it("parses named events across chunk boundaries", () => {
    const first = parseAssistantEvents('event: context\ndata: {"endpoint":"c","grounded":[],"grounding":"ok"}\n\nevent: delta\ndata: {"te');
    expect(first.events).toEqual([{ type: "context", data: { endpoint: "c", grounded: [], grounding: "ok" } }]);
    const second = parseAssistantEvents(`${first.rest}xt":"hi"}\n\nevent: ping\ndata: {}\n\n`);
    expect(second.events).toEqual([{ type: "delta", data: { text: "hi" } }]);
    expect(second.rest).toBe("");
  });

  it("sends finished turns as chat history and toggles on Mod+I", () => {
    const turn = (id: number, role: AssistantTurn["role"], extra: Partial<AssistantTurn> = {}): AssistantTurn => ({ id, role, content: `t${id}`, mode: "chat", ...extra });
    expect(chatHistory([turn(1, "user"), turn(2, "assistant", { error: new Error("x") }), turn(3, "user"), turn(4, "assistant", { streaming: true })])).toEqual([
      { role: "user", content: "t1" },
      { role: "user", content: "t3" },
    ]);
    const key = { key: "i", metaKey: true, ctrlKey: false, shiftKey: false, altKey: false };
    expect(isToggleKey(key)).toBe(true);
    expect(isToggleKey({ ...key, shiftKey: true })).toBe(false);
    expect(isToggleKey({ ...key, metaKey: false })).toBe(false);
  });
});

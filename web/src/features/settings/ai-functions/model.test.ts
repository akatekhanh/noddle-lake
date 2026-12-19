import type { ServingEndpoint } from "@/lib/api/endpoints/ai";
import { bodyOf, draftOf, effectiveEndpoint, endpointOptions, fits, NONE, sameDraft } from "./model";

const endpoint = (name: string, task?: "chat" | "embeddings", state: ServingEndpoint["state"] = "READY"): ServingEndpoint => ({
  id: name,
  name,
  state,
  creator: "ann",
  config: { served_entities: [task ? { name, external_model: { connection: "c", provider_model: "m", task } } : { name, entity_name: "main.ml.m", entity_version: "1" }] },
});

describe("AI function defaults", () => {
  it("resolves the endpoint each function calls", () => {
    const draft = draftOf({ chat_endpoint: "chat", embedding_endpoint: null, task_endpoints: { ai_mask: "pii" } });
    expect(effectiveEndpoint("ai_gen", draft)).toEqual({ endpoint: "chat", source: "default" });
    expect(effectiveEndpoint("ai_mask", draft)).toEqual({ endpoint: "pii", source: "override" });
    expect(effectiveEndpoint("ai_similarity", draft)).toBeNull();
  });

  it("sends a full replacement without empty overrides", () => {
    const draft = { chat: "", embedding: "emb", overrides: { ai_gen: "", ai_mask: "pii" } };
    expect(bodyOf(draft)).toEqual({ chat_endpoint: null, embedding_endpoint: "emb", task_endpoints: { ai_mask: "pii" } });
    expect(sameDraft(draft, { chat: "", embedding: "emb", overrides: { ai_mask: "pii" } })).toBe(true);
  });

  it("offers endpoints that fit the function and keeps an unlisted current value", () => {
    const list = [endpoint("emb", "embeddings"), endpoint("chat", "chat", "NOT_READY"), endpoint("custom")];
    expect(fits(list[0]!, "chat")).toBe(false);
    expect(fits(list[2]!, "embeddings")).toBe(true);
    expect(endpointOptions(list, "chat", "old", "No default")).toEqual([
      { value: NONE, label: "No default" },
      { value: "chat", label: "chat", hint: "chat, not ready" },
      { value: "custom", label: "custom", hint: "model" },
      { value: "old", label: "old", hint: "not listed" },
    ]);
    expect(endpointOptions(list, "embeddings", "", "Workspace default").map((o) => o.value)).toEqual([NONE, "custom", "emb"]);
  });
});

import { entityNames, evenSplit, fromConfig, initialDraft, newEntity, toConfig, trafficTotal, validate, hasErrors } from "./form";

describe("serving endpoint form", () => {
  it("requires a name, a complete entity and traffic that sums to 100", () => {
    const draft = initialDraft();
    draft.entities.push(newEntity("external_model", { percentage: "30" }));
    const errors = validate(draft);
    expect(errors.name).toBe("Name the endpoint.");
    expect(errors.entities[draft.entities[0]!.key]).toMatchObject({ model: expect.any(String), version: expect.any(String) });
    expect(errors.entities[draft.entities[1]!.key]).toMatchObject({ connection: expect.any(String), providerModel: expect.any(String) });
    expect(errors.traffic).toBe("Traffic adds up to 130%; it must be exactly 100%.");
  });

  it("accepts a valid split and rejects shares that are not whole numbers", () => {
    const a = newEntity("model_version", { model: "main.ml.churn", version: "2", percentage: "70" });
    const b = newEntity("model_version", { model: "main.ml.churn", version: "champion", percentage: "30" });
    expect(hasErrors(validate({ name: "churn", entities: [a, b] }))).toBe(false);
    const c = { ...b, percentage: "30.5" };
    const errors = validate({ name: "churn", entities: [a, c] });
    expect(errors.entities[c.key]?.percentage).toBe("A whole number from 0 to 100.");
    expect(trafficTotal([a, c])).toBe(70);
  });

  it("splits evenly with the remainder on the first entity", () => {
    expect(evenSplit(3)).toEqual([34, 33, 33]);
    expect(evenSplit(1)).toEqual([100]);
  });

  it("builds served entities, traffic and keeps the gateway settings of the base config", () => {
    const draft = {
      name: "churn",
      entities: [
        newEntity("model_version", { model: "main.ml.churn", version: "@champion", size: "Medium", scaleToZero: false, percentage: "50" }),
        newEntity("external_model", { connection: "openai-prod", providerModel: " gpt-4o-mini ", task: "chat", percentage: "50" }),
      ],
    };
    const config = toConfig(draft, { served_entities: [], usage_tracking: false, payload_logging: true, rate_limits: [{ key: "endpoint", calls: 10, renewal_period: "minute" }], guardrails: { pii: "mask", blocked_keywords: [] } });
    expect(config.served_entities).toEqual([
      { name: "churn-champion", entity_name: "main.ml.churn", entity_version: "champion", compute_size: "Medium", scale_to_zero: false },
      { name: "openai-prod-gpt-4o-mini", entity_name: "openai-prod", external_model: { connection: "openai-prod", provider_model: "gpt-4o-mini", task: "chat" } },
    ]);
    expect(config.traffic).toEqual([
      { served_entity: "churn-champion", percentage: 50 },
      { served_entity: "openai-prod-gpt-4o-mini", percentage: 50 },
    ]);
    expect(config).toMatchObject({ usage_tracking: false, payload_logging: true, guardrails: { pii: "mask" } });
    expect(fromConfig("churn", config).entities.map((e) => [e.kind, e.percentage])).toEqual([
      ["model_version", "50"],
      ["external_model", "50"],
    ]);
  });

  it("keeps the fallback list and inference table, dropping fallback entries whose entity is gone", () => {
    const draft = { name: "churn", entities: [newEntity("model_version", { model: "main.ml.churn", version: "2", percentage: "100" })] };
    const inference = { enabled: true, catalog: "main", schema: "ai", table_prefix: "churn" };
    const config = toConfig(draft, { served_entities: [], fallback: ["churn-2", "old-one"], inference_table: inference });
    expect(config.fallback).toEqual(["churn-2"]);
    expect(config.inference_table).toEqual(inference);
    expect(toConfig(draft)).not.toHaveProperty("fallback");
  });

  it("keeps served entity names unique", () => {
    const one = newEntity("model_version", { model: "a.b.m", version: "1" });
    expect(entityNames([one, { ...one, key: "x" }])).toEqual(["m-1", "m-1-2"]);
  });
});

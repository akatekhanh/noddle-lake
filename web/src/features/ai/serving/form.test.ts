import { entityNames, evenSplit, fromConfig, initialDraft, newEntity, toConfig, trafficTotal, validate, hasErrors } from "./form";
import { gatewayDraft, gatewaySummary, parseKeywords, validateGateway, withGateway } from "./gateway-form";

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

  it("keeps served entity names unique", () => {
    const one = newEntity("model_version", { model: "a.b.m", version: "1" });
    expect(entityNames([one, { ...one, key: "x" }])).toEqual(["m-1", "m-1-2"]);
  });
});

describe("gateway settings form", () => {
  const base = { served_entities: [{ name: "e" }], traffic: [{ served_entity: "e", percentage: 100 }] };

  it("turns limits, keywords and PII into the config and keeps entities", () => {
    const draft = gatewayDraft(base);
    draft.limits.principal.calls = "60";
    draft.limits.endpoint.tokens = "100000";
    draft.keywords = "secret project\n\nSecret Project\npassword";
    draft.pii = "block";
    draft.payloadLogging = true;
    const config = withGateway(base, draft);
    expect(config.served_entities).toEqual(base.served_entities);
    expect(config.rate_limits).toEqual([
      { key: "endpoint", renewal_period: "minute", tokens: 100000 },
      { key: "principal", renewal_period: "minute", calls: 60 },
    ]);
    expect(config.guardrails).toEqual({ blocked_keywords: ["secret project", "password"], pii: "block" });
    expect(config.payload_logging).toBe(true);
    expect(gatewaySummary(config)).toEqual(["100000 tokens a minute per endpoint", "60 calls a minute per caller", "2 blocked keywords", "PII blocked"]);
  });

  it("sends no guardrails when none are set and refuses limits that are not positive whole numbers", () => {
    const draft = gatewayDraft(base);
    expect(withGateway(base, draft).guardrails).toBeNull();
    draft.limits.endpoint.calls = "0";
    draft.limits.principal.tokens = "ten";
    expect(Object.keys(validateGateway(draft))).toEqual(["endpoint.calls", "principal.tokens"]);
    expect(parseKeywords(" a \nA\nb")).toEqual(["a", "b"]);
  });
});

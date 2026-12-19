import type { ServingEndpointConfig } from "@/lib/api/endpoints/ai";
import { gatewayDraft, gatewaySummary, newLimitRow, parseKeywords, validateGateway, withGateway } from "./gateway-form";
import { defaultPrefix, inferenceDraft, inferenceTableNames, splitTableName, validateInference, withInference } from "./inference-form";
import { evenShares, fallbackCandidates, hasTrafficErrors, moveItem, shareTotal, trafficDraft, validateTraffic, withTraffic } from "./traffic-form";

const base: ServingEndpointConfig = {
  served_entities: [{ name: "a" }, { name: "b" }, { name: "c" }],
  traffic: [
    { served_entity: "a", percentage: 80 },
    { served_entity: "b", percentage: 20 },
  ],
};

describe("gateway settings form", () => {
  it("turns limit rows, keywords and PII into the config and keeps entities, fallback and the inference table", () => {
    const config: ServingEndpointConfig = { ...base, fallback: ["b"], inference_table: { enabled: true, catalog: "main", schema: "ai", table_prefix: "x" } };
    const draft = gatewayDraft(config);
    draft.limits = [
      newLimitRow({ key: "endpoint", tokens: "100000" }),
      newLimitRow({ key: "principal", calls: "60" }),
      newLimitRow({ key: "user", principal: " ann@example.com ", calls: "600", tokens: "5000" }),
      newLimitRow({ key: "group", principal: "analysts", calls: "200" }),
      newLimitRow({ key: "service_principal", principal: "etl-bot", tokens: "9000" }),
    ];
    draft.keywords = "secret project\n\nSecret Project\npassword";
    draft.pii = "block";
    draft.payloadLogging = true;
    expect(validateGateway(draft)).toEqual({});
    const next = withGateway(config, draft);
    expect(next.served_entities).toEqual(config.served_entities);
    expect(next.fallback).toEqual(["b"]);
    expect(next.inference_table).toEqual(config.inference_table);
    expect(next.rate_limits).toEqual([
      { key: "endpoint", renewal_period: "minute", tokens: 100000 },
      { key: "principal", renewal_period: "minute", calls: 60 },
      { key: "user", principal: "ann@example.com", renewal_period: "minute", calls: 600, tokens: 5000 },
      { key: "group", principal: "analysts", renewal_period: "minute", calls: 200 },
      { key: "service_principal", principal: "etl-bot", renewal_period: "minute", tokens: 9000 },
    ]);
    expect(next.guardrails).toEqual({ blocked_keywords: ["secret project", "password"], pii: "block" });
    expect(gatewaySummary(next)).toEqual([
      "100000 tokens a minute per endpoint",
      "60 calls a minute per caller",
      "600 calls, 5000 tokens a minute for user ann@example.com",
      "200 calls a minute for group analysts",
      "9000 tokens a minute for service principal etl-bot",
      "fallback to 1 entity",
      "2 blocked keywords",
      "PII blocked",
    ]);
    // Round trip: the draft of the saved config holds the same rows.
    expect(gatewayDraft(next).limits.map(({ key, principal, calls, tokens }) => [key, principal, calls, tokens])).toEqual([
      ["endpoint", "", "", "100000"],
      ["principal", "", "60", ""],
      ["user", "ann@example.com", "600", "5000"],
      ["group", "analysts", "200", ""],
      ["service_principal", "etl-bot", "", "9000"],
    ]);
  });

  it("mirrors the server's limit rules: positive whole numbers, calls or tokens, a principal when named, one per key and principal", () => {
    const draft = gatewayDraft(base);
    expect(withGateway(base, draft).guardrails).toBeNull();
    const zero = newLimitRow({ key: "endpoint", calls: "0" });
    const words = newLimitRow({ key: "principal", tokens: "ten" });
    const empty = newLimitRow({ key: "principal" });
    const nameless = newLimitRow({ key: "group", calls: "5" });
    const first = newLimitRow({ key: "user", principal: "ann", calls: "5" });
    const twice = newLimitRow({ key: "user", principal: "ann", tokens: "5" });
    const otherKey = newLimitRow({ key: "service_principal", principal: "ann", calls: "5" });
    const endpointTwice = newLimitRow({ key: "endpoint", tokens: "5" });
    draft.limits = [zero, words, empty, nameless, first, twice, otherKey, endpointTwice];
    const errors = validateGateway(draft);
    expect(errors[zero.id]).toEqual({ calls: "A whole number above 0." });
    expect(errors[words.id]).toEqual({ tokens: "A whole number above 0." });
    expect(errors[empty.id]?.row).toBe("There is already a per caller limit.");
    expect(validateGateway({ ...draft, limits: [empty] })[empty.id]).toEqual({ row: "Set calls or tokens a minute, or remove the limit." });
    expect(errors[nameless.id]).toEqual({ principal: "Name the group." });
    expect(errors[first.id]).toBeUndefined();
    expect(errors[twice.id]).toEqual({ row: "ann already has a user limit." });
    expect(errors[otherKey.id]).toBeUndefined();
    expect(errors[endpointTwice.id]).toEqual({ row: "There is already an endpoint limit." });
    expect(parseKeywords(" a \nA\nb")).toEqual(["a", "b"]);
  });
});

describe("traffic and fallback form", () => {
  const names = ["a", "b", "c"];

  it("reads the split (a single entity without routes gets 100) and sends every entity's share with the fallback", () => {
    const draft = trafficDraft({ ...base, fallback: ["c"] });
    expect(draft).toEqual({ shares: { a: "80", b: "20", c: "0" }, fallback: ["c"] });
    expect(trafficDraft({ served_entities: [{ name: "only" }] }).shares).toEqual({ only: "100" });
    draft.shares = { a: "50", b: "25", c: "25" };
    draft.fallback = ["b", "c"];
    expect(hasTrafficErrors(validateTraffic(draft, names))).toBe(false);
    const config = withTraffic({ ...base, rate_limits: [{ key: "endpoint", calls: 1 }] }, draft);
    expect(config.traffic).toEqual([
      { served_entity: "a", percentage: 50 },
      { served_entity: "b", percentage: 25 },
      { served_entity: "c", percentage: 25 },
    ]);
    expect(config.fallback).toEqual(["b", "c"]);
    expect(config.rate_limits).toEqual([{ key: "endpoint", calls: 1 }]);
  });

  it("refuses shares that are not whole numbers, a total other than 100, unknown or repeated fallback entities and more than 10", () => {
    const draft = { shares: { a: "50", b: "30.5", c: "200" }, fallback: [] as string[] };
    const errors = validateTraffic(draft, names);
    expect(errors.shares).toEqual({ b: "A whole number from 0 to 100.", c: "A whole number from 0 to 100." });
    expect(shareTotal(draft, names)).toBe(250);
    expect(errors.total).toBe("Traffic adds up to 250%; it must be exactly 100%.");
    const ok = { ...draft, shares: evenShares(names) };
    expect(ok.shares).toEqual({ a: "34", b: "33", c: "33" });
    expect(validateTraffic({ ...ok, fallback: ["zz"] }, names).fallback).toBe("zz is not a served entity of this endpoint.");
    expect(validateTraffic({ ...ok, fallback: ["a", "a"] }, names).fallback).toBe("a is in the fallback list twice.");
    const many = Array.from({ length: 11 }, (_, i) => `e${i}`);
    expect(validateTraffic({ shares: evenShares(many), fallback: many }, many).fallback).toBe("At most 10 fallback entities.");
  });

  it("moves fallback entries and lists what can still be added", () => {
    expect(moveItem(["a", "b", "c"], 2, -1)).toEqual(["a", "c", "b"]);
    expect(moveItem(["a", "b", "c"], 0, 1)).toEqual(["b", "a", "c"]);
    const same = ["a", "b"];
    expect(moveItem(same, 0, -1)).toBe(same);
    expect(moveItem(same, 1, 1)).toBe(same);
    expect(fallbackCandidates(names, ["b"])).toEqual(["a", "c"]);
  });
});

describe("inference table form", () => {
  it("defaults the prefix from the endpoint name and previews both tables", () => {
    expect(defaultPrefix("churn-api.v2")).toBe("churn_api_v2");
    expect(defaultPrefix("--")).toBe("endpoint");
    const draft = inferenceDraft(base, "churn-api");
    expect(draft).toEqual({ enabled: false, catalog: "", schema: "", prefix: "churn_api" });
    expect(inferenceTableNames(draft)).toBeNull();
    expect(inferenceTableNames({ ...draft, catalog: "main", schema: "ai" })).toEqual({ payload: "main.ai.churn_api_payload", traces: "main.ai.churn_api_traces" });
  });

  it("checks an enabled table's location and prefix only", () => {
    const draft = { enabled: true, catalog: "", schema: "", prefix: "bad-prefix" };
    expect(validateInference(draft)).toEqual({ location: "Pick the catalog and schema the tables go in.", prefix: "Letters, digits and _ only." });
    expect(validateInference({ ...draft, prefix: " " }).prefix).toBe("Name the table prefix.");
    expect(validateInference({ ...draft, enabled: false })).toEqual({});
  });

  it("sends the table when enabled, keeps a complete one when disabled, and null otherwise", () => {
    const on = { enabled: true, catalog: "main", schema: "ai", prefix: " churn " };
    expect(withInference(base, on).inference_table).toEqual({ enabled: true, catalog: "main", schema: "ai", table_prefix: "churn" });
    expect(withInference(base, { ...on, enabled: false }).inference_table).toEqual({ enabled: false, catalog: "main", schema: "ai", table_prefix: "churn" });
    expect(withInference(base, { enabled: false, catalog: "", schema: "", prefix: "x" }).inference_table).toBeNull();
    expect(withInference(base, on).traffic).toEqual(base.traffic);
    expect(inferenceDraft(withInference(base, on), "x")).toEqual({ ...on, prefix: "churn" });
  });

  it("splits full table names", () => {
    expect(splitTableName("main.ai.churn_traces")).toEqual(["main", "ai", "churn_traces"]);
    expect(splitTableName("main.ai")).toBeNull();
    expect(splitTableName("a..b")).toBeNull();
  });
});

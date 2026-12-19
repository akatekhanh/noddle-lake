import { entityNames, fromConfig, newEntity, toConfig, validate } from "../serving/form";
import { initialSpecForm, newFunction, newLookup, parsePairs, specOutputs, toSpecBody, validateSpec, type SpecForm } from "./feature-spec-form";

function form(patch: Partial<SpecForm> = {}): SpecForm {
  return {
    ...initialSpecForm(),
    catalog: "main",
    schema: "fs",
    name: "churn",
    lookups: [newLookup({ table: "main.fs.customers", lookupKey: "customer_id", features: "spend, visits", rename: "spend=spend_30d" })],
    functions: [newFunction({ fn: "main.fs.per_visit", bindings: "a=spend_30d, b=visits", output: "spend_per_visit" })],
    ...patch,
  };
}

describe("feature spec form", () => {
  it("builds the request body and the outputs in answer order", () => {
    const f = form();
    expect(specOutputs(f)).toEqual(["spend_30d", "visits", "spend_per_visit"]);
    expect(toSpecBody(f)).toEqual({
      full_name: "main.fs.churn",
      lookups: [{ table: "main.fs.customers", lookup_key: ["customer_id"], features: ["spend", "visits"], rename: { spend: "spend_30d" } }],
      functions: [{ function: "main.fs.per_visit", bindings: { a: "spend_30d", b: "visits" }, output_name: "spend_per_visit" }],
    });
  });

  it("refuses malformed pairs, unknown renames and duplicate outputs", () => {
    expect(parsePairs("a=b, c")).toBeNull();
    const bad = form({ lookups: [newLookup({ table: "main.fs.customers", lookupKey: "id", features: "spend", rename: "visits=v" })] });
    const errors = validateSpec(bad);
    expect(Object.values(errors.lookups)[0]?.rename).toMatch(/only columns/);
    const dup = form({ functions: [newFunction({ fn: "main.fs.f", bindings: "", output: "visits" })] });
    expect(validateSpec(dup).general).toMatch(/visits appears twice/);
    expect(validateSpec({ ...initialSpecForm(), lookups: [] }).general).toMatch(/Add a lookup/);
  });
});

describe("serving editor: feature spec entities", () => {
  it("sends entity_type feature_spec and reads it back", () => {
    const entity = newEntity("feature_spec", { featureSpec: "main.fs.churn" });
    expect(validate({ name: "churn-features", entities: [entity] }).entities[entity.key]).toEqual({});
    expect(entityNames([entity])).toEqual(["churn"]);
    const config = toConfig({ name: "churn-features", entities: [entity] });
    expect(config.served_entities).toEqual([{ name: "churn", entity_name: "main.fs.churn", entity_type: "feature_spec" }]);
    const back = fromConfig("churn-features", config);
    expect(back.entities[0]).toMatchObject({ kind: "feature_spec", featureSpec: "main.fs.churn", percentage: "100" });
    const empty = newEntity("feature_spec");
    expect(validate({ name: "x", entities: [empty] }).entities[empty.key]?.featureSpec).toMatch(/Pick a feature spec/);
  });
});

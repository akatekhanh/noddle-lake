import { initialFeatureForm, newColumn, toFeatureBody, validateFeature } from "../feature-tables/feature-form";
import { initialIndexForm, toIndexBody, validateIndex } from "./index-form";
import { validateQuery } from "./index-query";

describe("vector index form", () => {
  it("needs a text column and embedding endpoint, or a vector column and dimension", () => {
    const form = { ...initialIndexForm("vs"), catalog: "main", schema: "docs", name: "articles_idx", source: { catalog: "main", schema: "docs", table: "articles" }, primaryKey: "id" };
    expect(validateIndex(form)).toEqual({ textColumn: expect.any(String), embeddingEndpoint: expect.any(String) });
    expect(toIndexBody({ ...form, textColumn: "body", embeddingEndpoint: "embedder" })).toEqual({
      name: "main.docs.articles_idx",
      endpoint_name: "vs",
      source_table: "main.docs.articles",
      primary_key: "id",
      sync: "triggered",
      embedding_source_column: "body",
      embedding_endpoint: "embedder",
    });
    const vector = { ...form, embedding: "vector" as const, vectorColumn: "emb", dimension: "0" };
    expect(validateIndex(vector)).toEqual({ dimension: "A whole number from 1 to 4096." });
    expect(toIndexBody({ ...vector, dimension: "768", sync: "continuous" })).toMatchObject({ embedding_source_column: "emb", embedding_dimension: 768, sync: "continuous" });
  });

  it("checks the query text and result count", () => {
    expect(validateQuery("", "10")).toBe("Type what to search for.");
    expect(validateQuery("refunds", "101")).toBe("Results must be a whole number from 1 to 100.");
    expect(validateQuery("refunds", "5")).toBeNull();
  });
});

describe("feature table form", () => {
  it("needs a location, columns and a primary key; the timestamp key is not a primary key", () => {
    const form = { ...initialFeatureForm(), catalog: "main", schema: "fs", name: "customer_features" };
    form.columns = [newColumn("customer_id", "long"), newColumn("ts", "timestamp"), newColumn("spend", "double")];
    form.primaryKeys = ["customer_id"];
    expect(validateFeature({ ...form, primaryKeys: [] })).toEqual({ primaryKeys: "Pick at least one primary key column." });
    expect(validateFeature({ ...form, timestampKey: "customer_id" }).timestampKey).toBe("The timestamp key cannot also be a primary key column.");
    expect(validateFeature({ ...form, columns: [...form.columns, newColumn("Spend")] }).columns).toBe("Column Spend appears twice.");
    expect(toFeatureBody({ ...form, timestampKey: "ts" })).toEqual({
      full_name: "main.fs.customer_features",
      primary_keys: ["customer_id"],
      timestamp_key: "ts",
      columns: [
        { name: "customer_id", type: "long" },
        { name: "ts", type: "timestamp" },
        { name: "spend", type: "double" },
      ],
    });
  });
});

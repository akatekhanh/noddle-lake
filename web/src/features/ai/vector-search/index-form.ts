import type { CreateVectorIndex } from "@/lib/api/endpoints/ai";

// The create-index form as plain data (business-spec ai.vector_search): an
// index is a catalog object in a schema, built from a source table with a
// primary key and either a text column embedded by a serving endpoint or a
// vector column of a given dimension; triggered or continuous sync.

export type EmbeddingSource = "text" | "vector";

export type IndexForm = {
  endpoint: string;
  catalog: string;
  schema: string;
  name: string;
  source: { catalog: string; schema: string; table: string };
  primaryKey: string;
  embedding: EmbeddingSource;
  textColumn: string;
  embeddingEndpoint: string;
  vectorColumn: string;
  dimension: string;
  sync: "triggered" | "continuous";
};

export function initialIndexForm(endpoint = ""): IndexForm {
  return {
    endpoint,
    catalog: "",
    schema: "",
    name: "",
    source: { catalog: "", schema: "", table: "" },
    primaryKey: "",
    embedding: "text",
    textColumn: "",
    embeddingEndpoint: "",
    vectorColumn: "",
    dimension: "",
    sync: "triggered",
  };
}

export type IndexErrors = Partial<Record<"endpoint" | "location" | "name" | "source" | "primaryKey" | "textColumn" | "embeddingEndpoint" | "vectorColumn" | "dimension", string>>;

const IDENT = /^[A-Za-z_][A-Za-z0-9_]{0,127}$/;

export function sourceName(form: IndexForm): string {
  const { catalog, schema, table } = form.source;
  return table ? `${catalog}.${schema}.${table}` : "";
}

export function validateIndex(form: IndexForm): IndexErrors {
  const errors: IndexErrors = {};
  if (form.endpoint === "") errors.endpoint = "Pick a vector search endpoint.";
  if (form.catalog === "" || form.schema === "") errors.location = "Pick the catalog and schema the index goes in.";
  if (!IDENT.test(form.name.trim())) errors.name = "Letters, digits and underscores, starting with a letter or underscore.";
  if (sourceName(form) === "") errors.source = "Pick the source table.";
  if (form.primaryKey === "") errors.primaryKey = "Pick the primary key column.";
  if (form.embedding === "text") {
    if (form.textColumn === "") errors.textColumn = "Pick the text column to embed.";
    if (form.embeddingEndpoint === "") errors.embeddingEndpoint = "Pick a serving endpoint that computes embeddings.";
  } else {
    if (form.vectorColumn === "") errors.vectorColumn = "Pick the vector column.";
    const d = form.dimension.trim();
    if (!/^\d+$/.test(d) || Number(d) < 1 || Number(d) > 4096) errors.dimension = "A whole number from 1 to 4096.";
  }
  return errors;
}

export function toIndexBody(form: IndexForm): CreateVectorIndex {
  const base = {
    name: `${form.catalog}.${form.schema}.${form.name.trim()}`,
    endpoint_name: form.endpoint,
    source_table: sourceName(form),
    primary_key: form.primaryKey,
    sync: form.sync,
  };
  return form.embedding === "text"
    ? { ...base, embedding_source_column: form.textColumn, embedding_endpoint: form.embeddingEndpoint }
    : { ...base, embedding_source_column: form.vectorColumn, embedding_dimension: Number(form.dimension) };
}

import type { ServingEndpointConfig } from "@/lib/api/endpoints/ai";

// The inference table settings of one endpoint as plain data (openapi
// InferenceTableConfig, phase 13): where the AI gateway writes
// <prefix>_payload and <prefix>_traces. The prefix is a plain identifier
// (letters, digits, _), as the server checks.

export type InferenceDraft = { enabled: boolean; catalog: string; schema: string; prefix: string };

export type InferenceErrors = Partial<Record<"location" | "prefix", string>>;

export const PREFIX_RULE = "Letters, digits and _ only.";

const IDENTIFIER = /^[A-Za-z0-9_]+$/;

/** A prefix derived from the endpoint name: "churn-api" -> "churn_api". */
export function defaultPrefix(endpointName: string): string {
  return endpointName.replace(/[^A-Za-z0-9_]+/g, "_").replace(/^_+|_+$/g, "") || "endpoint";
}

export function inferenceDraft(config: ServingEndpointConfig, endpointName: string): InferenceDraft {
  const table = config.inference_table;
  if (!table) return { enabled: false, catalog: "", schema: "", prefix: defaultPrefix(endpointName) };
  return { enabled: table.enabled, catalog: table.catalog, schema: table.schema, prefix: table.table_prefix };
}

/** The two table names this draft names, or null while the location or prefix is missing or invalid. */
export function inferenceTableNames(draft: InferenceDraft): { payload: string; traces: string } | null {
  const prefix = draft.prefix.trim();
  if (!draft.catalog || !draft.schema || !IDENTIFIER.test(prefix)) return null;
  const base = `${draft.catalog}.${draft.schema}.${prefix}`;
  return { payload: `${base}_payload`, traces: `${base}_traces` };
}

/** Only an enabled table is checked; a disabled one is sent only when complete. */
export function validateInference(draft: InferenceDraft): InferenceErrors {
  if (!draft.enabled) return {};
  const errors: InferenceErrors = {};
  if (!draft.catalog || !draft.schema) errors.location = "Pick the catalog and schema the tables go in.";
  const prefix = draft.prefix.trim();
  if (prefix === "") errors.prefix = "Name the table prefix.";
  else if (!IDENTIFIER.test(prefix)) errors.prefix = PREFIX_RULE;
  return errors;
}

/**
 * The config with this inference table setting; everything else stays. A
 * disabled draft keeps its location when it is complete (so the server
 * knows which tables it stopped writing) and is null otherwise.
 */
export function withInference(config: ServingEndpointConfig, draft: InferenceDraft): ServingEndpointConfig {
  const complete = inferenceTableNames(draft) !== null;
  const inference_table =
    draft.enabled || complete ? { enabled: draft.enabled, catalog: draft.catalog, schema: draft.schema, table_prefix: draft.prefix.trim() } : null;
  return { ...config, inference_table };
}

/** "catalog.schema.table" split into its parts, or null for anything else. */
export function splitTableName(fullName: string): [string, string, string] | null {
  const parts = fullName.split(".");
  return parts.length === 3 && parts.every((p) => p !== "") ? (parts as [string, string, string]) : null;
}

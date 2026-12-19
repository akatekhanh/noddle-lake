import type { CreateFeatureSpec } from "./api";

// The create-feature-spec form as plain data (business-spec
// ai.feature_serving): lookups into feature tables (request fields matched
// to the primary keys, features to return, optional renames) and on-demand
// SQL functions whose parameters are bound to request fields or earlier
// outputs. Lists are typed comma-separated; pairs as `from=to`.

export type LookupDraft = { key: string; table: string; lookupKey: string; features: string; rename: string };
export type FunctionDraft = { key: string; fn: string; bindings: string; output: string };

export type SpecForm = {
  catalog: string;
  schema: string;
  name: string;
  comment: string;
  lookups: LookupDraft[];
  functions: FunctionDraft[];
};

let next = 0;
const nextKey = () => {
  next += 1;
  return `k${next}`;
};

export function newLookup(patch: Partial<LookupDraft> = {}): LookupDraft {
  return { key: nextKey(), table: "", lookupKey: "", features: "", rename: "", ...patch };
}

export function newFunction(patch: Partial<FunctionDraft> = {}): FunctionDraft {
  return { key: nextKey(), fn: "", bindings: "", output: "", ...patch };
}

export function initialSpecForm(): SpecForm {
  return { catalog: "", schema: "", name: "", comment: "", lookups: [newLookup()], functions: [] };
}

const IDENT = /^[A-Za-z_][A-Za-z0-9_]{0,127}$/;
const FULL_NAME = /^[^.\s]+\.[^.\s]+\.[^.\s]+$/;

/** "a, b ,c" -> ["a", "b", "c"]. */
export function parseList(text: string): string[] {
  return text
    .split(",")
    .map((s) => s.trim())
    .filter(Boolean);
}

/** "a=b, c=d" -> {a: "b", c: "d"}; null when a part is not `from=to`. */
export function parsePairs(text: string): Record<string, string> | null {
  const out: Record<string, string> = {};
  for (const part of parseList(text)) {
    const [from, to, ...rest] = part.split("=").map((s) => s.trim());
    if (!from || !to || rest.length > 0) return null;
    out[from] = to;
  }
  return out;
}

/** Output names in answer order: renamed lookup features, then function outputs. */
export function specOutputs(form: SpecForm): string[] {
  const out: string[] = [];
  for (const l of form.lookups) {
    const rename = parsePairs(l.rename) ?? {};
    for (const f of parseList(l.features)) out.push(rename[f] ?? f);
  }
  for (const f of form.functions) if (f.output.trim()) out.push(f.output.trim());
  return out;
}

export type LookupErrors = Partial<Record<"table" | "lookupKey" | "features" | "rename", string>>;
export type FunctionErrors = Partial<Record<"fn" | "bindings" | "output", string>>;
export type SpecErrors = {
  location?: string;
  name?: string;
  general?: string;
  lookups: Record<string, LookupErrors>;
  functions: Record<string, FunctionErrors>;
};

export function hasSpecErrors(e: SpecErrors): boolean {
  const nested = [...Object.values(e.lookups), ...Object.values(e.functions)].some((x) => Object.keys(x).length > 0);
  return Boolean(e.location || e.name || e.general || nested);
}

function lookupErrors(l: LookupDraft): LookupErrors {
  const e: LookupErrors = {};
  if (!FULL_NAME.test(l.table)) e.table = "Pick a feature table.";
  const keys = parseList(l.lookupKey);
  if (keys.length === 0) e.lookupKey = "Name the request fields matched to the table's primary keys, in order.";
  else if (keys.some((k) => !IDENT.test(k))) e.lookupKey = "Request fields are letters, digits and underscores.";
  const features = parseList(l.features);
  if (features.length === 0) e.features = "Name at least one column to return.";
  const rename = parsePairs(l.rename);
  if (rename === null) e.rename = "Write renames as column=output, separated by commas.";
  else if (Object.keys(rename).some((c) => !features.includes(c))) e.rename = "Rename only columns this lookup returns.";
  return e;
}

function functionErrors(f: FunctionDraft): FunctionErrors {
  const e: FunctionErrors = {};
  if (!FULL_NAME.test(f.fn.trim())) e.fn = "Name the function as catalog.schema.function.";
  if (parsePairs(f.bindings) === null) e.bindings = "Write bindings as parameter=field, separated by commas.";
  if (!IDENT.test(f.output.trim())) e.output = "Name the output: letters, digits and underscores.";
  return e;
}

export function validateSpec(form: SpecForm): SpecErrors {
  const errors: SpecErrors = { lookups: {}, functions: {} };
  if (form.catalog === "" || form.schema === "") errors.location = "Pick the catalog and schema the spec goes in.";
  if (!IDENT.test(form.name.trim())) errors.name = "Letters, digits and underscores, starting with a letter or underscore.";
  if (form.lookups.length === 0 && form.functions.length === 0) errors.general = "Add a lookup or an on-demand function.";
  for (const l of form.lookups) errors.lookups[l.key] = lookupErrors(l);
  for (const f of form.functions) errors.functions[f.key] = functionErrors(f);
  const outputs = specOutputs(form);
  const dup = outputs.find((o, i) => outputs.indexOf(o) !== i);
  if (!errors.general && dup) errors.general = `Output ${dup} appears twice; rename one.`;
  return errors;
}

export function toSpecBody(form: SpecForm): CreateFeatureSpec {
  return {
    full_name: `${form.catalog}.${form.schema}.${form.name.trim()}`,
    lookups: form.lookups.map((l) => {
      const rename = parsePairs(l.rename) ?? {};
      return { table: l.table, lookup_key: parseList(l.lookupKey), features: parseList(l.features), ...(Object.keys(rename).length ? { rename } : {}) };
    }),
    functions: form.functions.map((f) => ({ function: f.fn.trim(), bindings: parsePairs(f.bindings) ?? {}, output_name: f.output.trim() })),
    ...(form.comment.trim() ? { comment: form.comment.trim() } : {}),
  };
}

/** An example invocations body for a spec: one record with each lookup key. */
export function exampleRequest(lookupKeys: string[][]): string {
  const record: Record<string, string> = {};
  for (const keys of lookupKeys) for (const k of keys) record[k] = "...";
  return JSON.stringify({ dataframe_records: [record] }, null, 2);
}

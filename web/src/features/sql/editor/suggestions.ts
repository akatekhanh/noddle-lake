import type { CompletionContext, TableRef } from "./completion-context";
import { quoteIdent } from "./sql-lexer";
import { VOCABULARY } from "./sql-keywords";

// Completion items for a context, from catalog metadata the caller has
// already loaded. Lists not loaded yet are returned in `needs`; the editor
// loads them and asks again. Pure, for tests.

export type SuggestionKind = "catalog" | "schema" | "table" | "column" | "keyword" | "function";

export type Suggestion = { label: string; insert: string; kind: SuggestionKind; detail?: string };

export type ColumnMeta = { name: string; type?: string };
export type TableMeta = { name: string; columns: ColumnMeta[] };

/** Catalog metadata as far as it is loaded: undefined = not loaded (yet). */
export type Metadata = {
  catalogs: string[] | undefined;
  schemas: (catalog: string) => string[] | undefined;
  tables: (catalog: string, schema: string) => TableMeta[] | undefined;
};

export type Need = { kind: "schemas"; catalog: string } | { kind: "tables"; catalog: string; schema: string };

/**
 * The tab's context: default catalog and schema on a warehouse; on the
 * serving target `marts` holds the mart names, which are the only tables
 * there (marts are not catalog objects, so no catalog names are offered).
 */
export type Defaults = { catalog: string; schema: string; marts?: string[] };

const LIMIT = 50;
const eq = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();

/** Prefix matches first, then other substring matches, each alphabetical within its kind order. */
function rank(items: Suggestion[], partial: string): Suggestion[] {
  const needle = partial.toLowerCase();
  const scored = items.flatMap((item, order) => {
    const label = item.label.toLowerCase();
    if (needle === "") return [{ item, score: 0, order }];
    if (label.startsWith(needle)) return [{ item, score: 0, order }];
    if (label.includes(needle)) return [{ item, score: 1, order }];
    return [];
  });
  scored.sort((a, b) => a.score - b.score || a.order - b.order);
  const seen = new Set<string>();
  const out: Suggestion[] = [];
  for (const { item } of scored) {
    const key = `${item.kind}:${item.label}`;
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(item);
    if (out.length >= LIMIT) break;
  }
  return out;
}

/** Resolves a reference's parts to catalog, schema and table with the tab's defaults. */
export function resolveRef(parts: string[], defaults: Defaults): { catalog: string; schema: string; table: string } | null {
  if (parts.length === 3) return { catalog: parts[0]!, schema: parts[1]!, table: parts[2]! };
  if (parts.length === 2 && defaults.catalog) return { catalog: defaults.catalog, schema: parts[0]!, table: parts[1]! };
  if (parts.length === 1 && defaults.catalog && defaults.schema) return { catalog: defaults.catalog, schema: defaults.schema, table: parts[0]! };
  return null;
}

export function suggest(context: CompletionContext, meta: Metadata, defaults: Defaults): { items: Suggestion[]; needs: Need[] } {
  const items: Suggestion[] = [];
  const needs: Need[] = [];
  const named = (label: string, kind: SuggestionKind, detail?: string) => items.push({ label, insert: quoteIdent(label), kind, detail });

  const schemasOf = (catalog: string) => {
    const list = meta.schemas(catalog);
    if (list === undefined) needs.push({ kind: "schemas", catalog });
    for (const schema of list ?? []) named(schema, "schema", catalog);
  };
  const tablesOf = (catalog: string, schema: string) => {
    const list = meta.tables(catalog, schema);
    if (list === undefined) needs.push({ kind: "tables", catalog, schema });
    return list ?? [];
  };
  const columnsOf = (ref: TableRef) => {
    const resolved = resolveRef(ref.parts, defaults);
    if (!resolved) return;
    const table = tablesOf(resolved.catalog, resolved.schema).find((t) => eq(t.name, resolved.table));
    for (const column of table?.columns ?? []) named(column.name, "column", column.type ? `${column.type} - ${ref.alias ?? resolved.table}` : (ref.alias ?? resolved.table));
  };

  const { qualifiers: q, clause } = context;
  const vocabulary = () => {
    for (const { word, kind } of VOCABULARY) {
      const lower = context.partial !== "" && context.partial === context.partial.toLowerCase();
      const text = lower ? word.toLowerCase() : word;
      items.push({ label: text, insert: kind === "function" ? `${text}(` : text, kind });
    }
  };
  if (defaults.marts) {
    if (q.length === 0) {
      for (const mart of defaults.marts) named(mart, "table", "mart");
      if (clause !== "table") for (const ref of context.tables) if (ref.alias) items.push({ label: ref.alias, insert: quoteIdent(ref.alias), kind: "table", detail: ref.parts.join(".") });
      if (clause !== "table" || context.partial !== "") vocabulary();
    }
  } else if (q.length === 0) {
    if (clause !== "table") {
      for (const ref of context.tables) columnsOf(ref);
      for (const ref of context.tables) if (ref.alias) items.push({ label: ref.alias, insert: quoteIdent(ref.alias), kind: "table", detail: ref.parts.join(".") });
    }
    if (clause === "table" && defaults.catalog && defaults.schema) {
      for (const table of tablesOf(defaults.catalog, defaults.schema)) named(table.name, "table", `${defaults.catalog}.${defaults.schema}`);
    }
    if (clause === "table" && defaults.catalog) schemasOf(defaults.catalog);
    for (const catalog of meta.catalogs ?? []) named(catalog, "catalog");
    if (clause !== "table" || context.partial !== "") vocabulary();
  } else if (q.length === 1) {
    const ref = context.tables.find((t) => (t.alias && eq(t.alias, q[0]!)) || (!t.alias && eq(t.parts[t.parts.length - 1]!, q[0]!)));
    if (ref) columnsOf(ref);
    else schemasOf(q[0]!);
    if (defaults.catalog && !ref) for (const table of tablesOf(defaults.catalog, q[0]!)) named(table.name, "table", `${defaults.catalog}.${q[0]}`);
  } else if (q.length === 2) {
    for (const table of tablesOf(q[0]!, q[1]!)) named(table.name, "table", `${q[0]}.${q[1]}`);
  } else {
    columnsOf({ parts: q, alias: null });
  }
  const unique = needs.filter((need, i) => needs.findIndex((n) => JSON.stringify(n) === JSON.stringify(need)) === i);
  const ranked = rank(items, context.partial);
  // Nothing to add when the only match is what is already typed.
  const done = ranked.length === 1 && ranked[0]!.label === context.partial;
  return { items: done ? [] : ranked, needs: unique };
}

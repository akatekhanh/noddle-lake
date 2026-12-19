import type { ExecuteStatement } from "@/lib/api/endpoints/warehouse";
import type { DashboardFilter, Dataset, Definition, ParameterType } from "./api";

// Turns a dataset and the filter bar's values into one executeStatement
// request (business-spec dashboards, data_paths.dashboard_query). Values are
// NEVER spliced into SQL text: a parameter filter sets a declared
// parameter, a field filter wraps the dataset as
//   SELECT * FROM (<sql>) AS _d WHERE "<column>" = :__f_<filter id>
// and binds the value as that named parameter. Column names and filter ids
// are identifiers the metastore checked when the definition was saved;
// they are still quoted here.

export type StatementParameter = NonNullable<ExecuteStatement["parameters"]>[number];

/** The filter bar's state: filter id -> chosen value; null clears it ("All"). Absent ids use the filter's default. */
export type FilterValues = Record<string, string | null>;

export type DatasetRequest = Pick<ExecuteStatement, "statement" | "parameters" | "catalog" | "schema">;

/** The SQL type a dashboard parameter binds as (string binds untyped, as text). */
export const SQL_TYPE: Record<ParameterType, string | null> = {
  string: null,
  long: "BIGINT",
  double: "DOUBLE",
  boolean: "BOOLEAN",
  date: "DATE",
  timestamp: "TIMESTAMP",
};

/** Prefix of the named parameters field filters bind. */
export const FIELD_PARAM_PREFIX = "__f_";

/** A double-quoted identifier, inner quotes doubled. */
export function quoteIdent(name: string): string {
  return `"${name.replaceAll('"', '""')}"`;
}

/** The dataset's SQL without trailing semicolons or whitespace (it is wrapped as a subquery). */
export function bareSql(sql: string): string {
  return sql.replace(/[\s;]+$/u, "");
}

/** The value a filter holds now: the bar's choice, else its default; "" counts as unset. */
export function filterValue(filter: DashboardFilter, values: FilterValues): string | null {
  const v = Object.prototype.hasOwnProperty.call(values, filter.id) ? values[filter.id] : (filter.default ?? null);
  return v === undefined || v === null || v === "" ? null : v;
}

function param(name: string, value: string | null, type: string | null): StatementParameter {
  return type ? { name, value, type } : { name, value };
}

/** Filters of `def` that target `dataset`. */
export function filtersOf(def: Pick<Definition, "filters">, dataset: string): DashboardFilter[] {
  return (def.filters ?? []).filter((f) => f.datasets.includes(dataset));
}

/**
 * The executeStatement body of one dataset under the current filter values.
 * `skipFilter` leaves one field filter out (its own value list).
 */
export function datasetRequest(def: Pick<Definition, "filters">, dataset: Dataset, values: FilterValues, skipFilter?: string): DatasetRequest {
  const filters = filtersOf(def, dataset.name).filter((f) => f.id !== skipFilter);
  const parameters: StatementParameter[] = (dataset.parameters ?? []).map((p) => {
    const bound = filters.find((f) => f.kind === "parameter" && f.parameter === p.name && filterValue(f, values) !== null);
    const value = bound ? filterValue(bound, values) : (p.default ?? null);
    return param(p.name, value, SQL_TYPE[p.type]);
  });
  const conditions: string[] = [];
  for (const f of filters) {
    const value = filterValue(f, values);
    if (f.kind !== "field" || !f.column || value === null) continue;
    const name = `${FIELD_PARAM_PREFIX}${f.id}`;
    conditions.push(`${quoteIdent(f.column)} = :${name}`);
    parameters.push(param(name, value, null));
  }
  const sql = bareSql(dataset.sql);
  const statement = conditions.length === 0 ? sql : `SELECT * FROM (\n${sql}\n) AS _d WHERE ${conditions.join(" AND ")}`;
  return {
    statement,
    parameters,
    ...(dataset.catalog ? { catalog: dataset.catalog } : {}),
    ...(dataset.schema ? { schema: dataset.schema } : {}),
  };
}

/** Distinct values of a field filter's column, from its first target dataset under the other filters. */
export function filterOptionsRequest(def: Pick<Definition, "filters" | "datasets">, filter: DashboardFilter, values: FilterValues): DatasetRequest | null {
  if (filter.kind !== "field" || !filter.column) return null;
  const dataset = def.datasets.find((d) => d.name === filter.datasets[0]);
  if (!dataset) return null;
  const inner = datasetRequest(def, dataset, values, filter.id);
  const col = quoteIdent(filter.column);
  return {
    ...inner,
    statement: `SELECT DISTINCT ${col} AS value FROM (\n${inner.statement}\n) AS _o WHERE ${col} IS NOT NULL ORDER BY 1 LIMIT 200`,
  };
}

/** A stable cache key part for a request (react-query). */
export function requestKey(r: DatasetRequest): string {
  return JSON.stringify([r.statement, r.parameters ?? [], r.catalog ?? null, r.schema ?? null]);
}

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { refreshAfterWrite } from "@/lib/api/query-client";
import {
  createCatalog,
  createSchema,
  deleteCatalog,
  getBindings,
  getCatalog,
  getSchema,
  getTable,
  listCatalogs,
  listSchemas,
  listTables,
  updateBindings,
  updateCatalog,
} from "@/lib/api/endpoints/catalog";
import {
  getTablePolicies,
  removeColumnMask,
  removeRowFilter,
  setColumnMask,
  setRowFilter,
} from "@/lib/api/endpoints/policies";
import type { CreateCatalog, CreateSchema, UpdateCatalog, UpdateWorkspaceBindings } from "@/lib/api/types";

// Query keys and hooks of the catalog area. Keys are hierarchical so one
// invalidate refreshes a subtree (e.g. ["catalog", name] after a change).
export const catalogKeys = {
  all: ["catalog"] as const,
  list: () => ["catalog", "list"] as const,
  /** Everything cached under one catalog: detail, bindings, schemas, tables. */
  catalog: (catalog: string) => ["catalog", catalog] as const,
  detail: (catalog: string) => ["catalog", catalog, "detail"] as const,
  bindings: (catalog: string) => ["catalog", catalog, "bindings"] as const,
  schemas: (catalog: string) => ["catalog", catalog, "schemas"] as const,
  schema: (catalog: string, schema: string) => ["catalog", catalog, "schema", schema, "detail"] as const,
  tables: (catalog: string, schema: string) => ["catalog", catalog, "schema", schema, "tables"] as const,
  table: (name: string) => ["table", name, "detail"] as const,
  policies: (name: string) => ["table", name, "policies"] as const,
};

export function useCatalogs() {
  return useQuery({ queryKey: catalogKeys.list(), queryFn: listCatalogs });
}

export function useCatalog(catalog: string) {
  return useQuery({ queryKey: catalogKeys.detail(catalog), queryFn: () => getCatalog(catalog) });
}

export function useSchemas(catalog: string) {
  return useQuery({ queryKey: catalogKeys.schemas(catalog), queryFn: () => listSchemas(catalog) });
}

/** One schema (getSchema): visible exactly when listSchemas would list it. */
export function useSchema(catalog: string, schema: string) {
  return useQuery({ queryKey: catalogKeys.schema(catalog, schema), queryFn: () => getSchema(`${catalog}.${schema}`) });
}

export function useTables(catalog: string, schema: string) {
  return useQuery({ queryKey: catalogKeys.tables(catalog, schema), queryFn: () => listTables(catalog, schema) });
}

export function useTable(name: string) {
  return useQuery({ queryKey: catalogKeys.table(name), queryFn: () => getTable(name) });
}

export function useBindings(catalog: string) {
  return useQuery({ queryKey: catalogKeys.bindings(catalog), queryFn: () => getBindings(catalog) });
}

/** `enabled` false skips the call (system tables take no policies). */
export function useTablePolicies(name: string, enabled = true) {
  return useQuery({ queryKey: catalogKeys.policies(name), queryFn: () => getTablePolicies(name), enabled });
}

export function useCreateCatalog() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: CreateCatalog) => createCatalog(body),
    onSuccess: () => refreshAfterWrite(client, catalogKeys.list()),
  });
}

export function useUpdateCatalog(catalog: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: UpdateCatalog) => updateCatalog(catalog, body),
    onSuccess: (data) => {
      client.setQueryData(catalogKeys.detail(catalog), data);
      void refreshAfterWrite(client, catalogKeys.list());
      void refreshAfterWrite(client, catalogKeys.bindings(catalog));
    },
  });
}

/** Drops a catalog; its cached subtree goes and the catalog lists refresh. */
export function useDeleteCatalog(catalog: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (force: boolean) => deleteCatalog(catalog, force),
    onSuccess: () => {
      client.removeQueries({ queryKey: catalogKeys.catalog(catalog) });
      return refreshAfterWrite(client, catalogKeys.list());
    },
  });
}

export function useUpdateBindings(catalog: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: UpdateWorkspaceBindings) => updateBindings(catalog, body),
    onSuccess: (data) => client.setQueryData(catalogKeys.bindings(catalog), data),
  });
}

export function useCreateSchema(catalog: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: Omit<CreateSchema, "catalog_name">) => createSchema({ ...body, catalog_name: catalog }),
    onSuccess: () => refreshAfterWrite(client, catalogKeys.schemas(catalog)),
  });
}

type PolicyChange =
  | { kind: "set-row-filter"; expression: string }
  | { kind: "remove-row-filter" }
  | { kind: "set-mask"; column: string; expression: string }
  | { kind: "remove-mask"; column: string };

export function usePolicyMutation(table: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (change: PolicyChange) => {
      switch (change.kind) {
        case "set-row-filter":
          return setRowFilter(table, change.expression);
        case "remove-row-filter":
          return removeRowFilter(table);
        case "set-mask":
          return setColumnMask(table, change.column, change.expression);
        case "remove-mask":
          return removeColumnMask(table, change.column);
      }
    },
    onSuccess: (data) => client.setQueryData(catalogKeys.policies(table), data),
  });
}

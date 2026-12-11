import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { catalogKeys } from "@/features/catalog/queries";
import { listSchemas, listTables } from "@/lib/api/endpoints/catalog";
import { createMart, listMarts, refreshMart } from "@/lib/api/endpoints/serving";
import { NO_SIGN_IN_REDIRECT, refreshAfterWrite } from "@/lib/api/query-client";
import type { CreateMart, Mart } from "@/lib/api/types";
import { runServingQuery } from "@/lib/gateway/run-query";

// Query keys and hooks of the SQL area. Mart copy jobs show up under Jobs
// through listJobs.
export const sqlKeys = {
  marts: (ws: string) => ["serving", ws, "marts"] as const,
};

export function useMarts() {
  const { workspace } = useWorkspaceRoute();
  return useQuery({ queryKey: sqlKeys.marts(workspace.id), queryFn: listMarts });
}

function useMartWrite<T>(write: (input: T) => Promise<Mart>) {
  const { workspace } = useWorkspaceRoute();
  const client = useQueryClient();
  return useMutation({
    mutationFn: write,
    onSuccess: () => {
      void refreshAfterWrite(client, sqlKeys.marts(workspace.id));
    },
  });
}

export function useCreateMart() {
  return useMartWrite((body: CreateMart) => createMart(body));
}

export function useRefreshMart() {
  return useMartWrite((id: string) => refreshMart(id));
}

/** Refreshes the mart list (e.g. once a copy job finished and served_snapshot_id moved). */
export function useInvalidateMarts() {
  const { workspace } = useWorkspaceRoute();
  const client = useQueryClient();
  return () => client.invalidateQueries({ queryKey: sqlKeys.marts(workspace.id) });
}

/** Runs SQL on the query gateway; its 401 concerns the data token, not the session. */
export function useRunQuery() {
  const { workspace } = useWorkspaceRoute();
  return useMutation({
    mutationFn: (sql: string) => runServingQuery(workspace.name, sql),
    meta: NO_SIGN_IN_REDIRECT,
  });
}

// Lazy catalog listings for the source-table picker (shared cache with the catalog area).
export function usePickerSchemas(catalog: string) {
  return useQuery({ queryKey: catalogKeys.schemas(catalog), queryFn: () => listSchemas(catalog), enabled: catalog !== "" });
}

export function usePickerTables(catalog: string, schema: string) {
  return useQuery({
    queryKey: catalogKeys.tables(catalog, schema),
    queryFn: () => listTables(catalog, schema),
    enabled: catalog !== "" && schema !== "",
  });
}

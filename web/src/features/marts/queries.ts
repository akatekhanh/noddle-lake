import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useCallback } from "react";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { catalogKeys } from "@/features/catalog/queries";
import { listSchemas, listTables } from "@/lib/api/endpoints/catalog";
import { createMart, listMarts, refreshMart } from "@/lib/api/endpoints/serving";
import { refreshAfterWrite } from "@/lib/api/query-client";
import type { CreateMart, Mart } from "@/lib/api/types";

// Query keys and hooks of the Marts area (serving copies of lake tables).
// Mart copy jobs show up under Jobs through listJobs.
export const martKeys = {
  list: (ws: string) => ["serving", ws, "marts"] as const,
};

/** The workspace's marts whose source table the caller may SELECT. */
export function useMarts(enabled = true) {
  const { workspace } = useWorkspaceRoute();
  return useQuery({ queryKey: martKeys.list(workspace.id), queryFn: listMarts, enabled });
}

function useMartWrite<T>(write: (input: T) => Promise<Mart>) {
  const { workspace } = useWorkspaceRoute();
  const client = useQueryClient();
  return useMutation({
    mutationFn: write,
    onSuccess: () => {
      void refreshAfterWrite(client, martKeys.list(workspace.id));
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
  return useCallback(() => client.invalidateQueries({ queryKey: martKeys.list(workspace.id) }), [client, workspace.id]);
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

/** The SQL editor link that opens a tab with `select * from <mart> limit 100` on the serving target. */
export function martQueryHref(root: string, mart: Pick<Mart, "target_table">): string {
  return `${root}/sql?${new URLSearchParams({ mart: mart.target_table }).toString()}`;
}

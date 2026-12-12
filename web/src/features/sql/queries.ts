import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useCallback } from "react";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { catalogKeys } from "@/features/catalog/queries";
import { listSchemas, listTables } from "@/lib/api/endpoints/catalog";
import type { Compute } from "@/lib/api/endpoints/compute";
import { createMart, listMarts, refreshMart } from "@/lib/api/endpoints/serving";
import { listWarehouses } from "@/lib/api/endpoints/warehouse";
import { pollWhile } from "@/lib/api/polling";
import { refreshAfterWrite } from "@/lib/api/query-client";
import type { CreateMart, Mart } from "@/lib/api/types";

// Query keys and hooks of the SQL area. Mart copy jobs show up under Jobs
// through listJobs.
export const sqlKeys = {
  marts: (ws: string) => ["serving", ws, "marts"] as const,
  warehouses: (ws: string) => ["sql", ws, "warehouses"] as const,
};

/** A warehouse whose state changes on its own soon (polled while shown). */
export function isWarehouseTransitioning(warehouse: Compute): boolean {
  return warehouse.state === "starting" || warehouse.state === "stopping";
}

/** SQL warehouses the caller can use; polled while one starts or stops. */
export function useWarehouses() {
  const { workspace } = useWorkspaceRoute();
  return useQuery({
    queryKey: sqlKeys.warehouses(workspace.id),
    queryFn: listWarehouses,
    ...pollWhile<Compute[]>((data) => Boolean(data?.some(isWarehouseTransitioning))),
  });
}

/** Re-reads warehouse states (a statement may have started a stopped warehouse). */
export function useInvalidateWarehouses() {
  const { workspace } = useWorkspaceRoute();
  const client = useQueryClient();
  return useCallback(() => void client.invalidateQueries({ queryKey: sqlKeys.warehouses(workspace.id) }), [client, workspace.id]);
}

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

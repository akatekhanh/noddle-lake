import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useCallback } from "react";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import type { Compute } from "@/lib/api/endpoints/compute";
import { listWarehouses } from "@/lib/api/endpoints/warehouse";
import { pollWhile } from "@/lib/api/polling";

// Query keys and hooks of the SQL area. Marts live in features/marts.
export const sqlKeys = {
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

// Marts are their own area now; the editor (and the workflow task target)
// still read the mart list and the picker's schema listing from here.
export { useMarts, usePickerSchemas } from "@/features/marts/queries";

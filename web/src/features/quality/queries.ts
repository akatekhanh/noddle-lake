"use client";

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { runStatement } from "@/features/dashboards/run-dataset";
import type { DatasetRequest } from "@/features/dashboards/statement";
import { requestKey } from "@/features/dashboards/statement";
import { listWarehouses } from "@/lib/api/endpoints/warehouse";
import {
  createQualityMonitor,
  deleteQualityMonitor,
  getQualityMonitor,
  listQualityMonitorRefreshes,
  runQualityMonitorRefresh,
  updateQualityMonitor,
  type CreateQualityMonitor,
  type QualityMonitor,
  type QualityMonitorDefinition,
} from "@/lib/api/endpoints/quality";

// Query keys and hooks of a table's Quality tab. The monitor and its
// refreshes come from the metastore (M1); metric rows come from the metric
// tables through a SQL warehouse (runStatement, as dashboards do), cached
// per warehouse and statement.

export const qualityKeys = {
  monitor: (table: string) => ["table", table, "quality", "monitor"] as const,
  refreshes: (table: string) => ["table", table, "quality", "refreshes"] as const,
  warehouses: (ws: string) => ["quality", ws, "warehouses"] as const,
  metrics: (ws: string, warehouse: string, request: DatasetRequest) => ["quality", ws, "metrics", warehouse, requestKey(request)] as const,
};

/** The table's monitor; data is null when it has none. */
export function useQualityMonitor(table: string, enabled = true) {
  return useQuery({ queryKey: qualityKeys.monitor(table), queryFn: () => getQualityMonitor(table), enabled });
}

/** Refreshes newest first; polled while one is pending or running. */
export function useQualityRefreshes(table: string, enabled = true) {
  return useQuery({
    queryKey: qualityKeys.refreshes(table),
    queryFn: () => listQualityMonitorRefreshes(table),
    enabled,
    refetchInterval: (query) => (query.state.data?.some((r) => r.state === "pending" || r.state === "running") ? 5000 : false),
  });
}

function useStore(table: string) {
  const client = useQueryClient();
  return (monitor: QualityMonitor | null) => {
    client.setQueryData(qualityKeys.monitor(table), monitor);
    void client.invalidateQueries({ queryKey: qualityKeys.refreshes(table) });
  };
}

export function useCreateQualityMonitor(table: string) {
  const store = useStore(table);
  return useMutation({ mutationFn: (body: CreateQualityMonitor) => createQualityMonitor(table, body), onSuccess: store });
}

export function useUpdateQualityMonitor(table: string) {
  const store = useStore(table);
  return useMutation({ mutationFn: (body: QualityMonitorDefinition) => updateQualityMonitor(table, body), onSuccess: store });
}

export function useDeleteQualityMonitor(table: string) {
  const store = useStore(table);
  return useMutation({ mutationFn: () => deleteQualityMonitor(table), onSuccess: () => store(null) });
}

export function useRunQualityRefresh(table: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: () => runQualityMonitorRefresh(table),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: qualityKeys.refreshes(table) });
      void client.invalidateQueries({ queryKey: qualityKeys.monitor(table) });
    },
  });
}

/** SQL warehouses the caller holds CAN_USE on. */
export function useQualityWarehouses() {
  const { workspace } = useWorkspaceRoute();
  return useQuery({ queryKey: qualityKeys.warehouses(workspace.id), queryFn: listWarehouses, staleTime: 60_000 });
}

/** One statement over a metric table on `warehouse`, as the viewer; cached 5 minutes. */
export function useMetricRows(warehouse: string | null, request: DatasetRequest | null) {
  const { workspace } = useWorkspaceRoute();
  return useQuery({
    queryKey: qualityKeys.metrics(workspace.id, warehouse ?? "", request ?? { statement: "" }),
    queryFn: ({ signal }) => runStatement(workspace.name, warehouse!, request!, signal),
    enabled: Boolean(warehouse) && request !== null,
    staleTime: 5 * 60_000,
    placeholderData: (previous) => previous,
    retry: false,
  });
}

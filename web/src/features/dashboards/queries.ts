"use client";

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { getAiFunctionSettings } from "@/lib/api/endpoints/ai-functions";
import { listWarehouses } from "@/lib/api/endpoints/warehouse";
import {
  createDashboard,
  deleteDashboard,
  getDashboard,
  listDashboards,
  publishDashboard,
  updateDashboard,
  type Dashboard,
  type Definition,
} from "./api";

// Query keys and hooks of the dashboards area, per workspace. Dataset rows
// have their own keys (run-dataset.ts) under the same prefix.
export const dashboardKeys = {
  all: (ws: string) => ["dashboards", ws] as const,
  list: (ws: string) => ["dashboards", ws, "list"] as const,
  detail: (ws: string, id: string) => ["dashboards", ws, "dashboard", id] as const,
  warehouses: (ws: string) => ["dashboards", ws, "warehouses"] as const,
  aiSettings: (ws: string) => ["dashboards", ws, "ai-functions"] as const,
};

function useWs() {
  return useWorkspaceRoute().workspace;
}

export function useDashboards() {
  const ws = useWs();
  return useQuery({ queryKey: dashboardKeys.list(ws.id), queryFn: listDashboards });
}

export function useDashboard(id: string) {
  const ws = useWs();
  return useQuery({ queryKey: dashboardKeys.detail(ws.id, id), queryFn: () => getDashboard(id), enabled: id !== "" });
}

function useStore() {
  const ws = useWs();
  const client = useQueryClient();
  return (saved: Dashboard) => {
    client.setQueryData(dashboardKeys.detail(ws.id, saved.id), saved);
    void client.invalidateQueries({ queryKey: dashboardKeys.list(ws.id) });
  };
}

export function useCreateDashboard() {
  const store = useStore();
  return useMutation({ mutationFn: (body: Definition) => createDashboard(body), onSuccess: store });
}

export function useUpdateDashboard(id: string) {
  const store = useStore();
  return useMutation({ mutationFn: (body: Definition) => updateDashboard(id, body), onSuccess: store });
}

export function usePublishDashboard(id: string) {
  const store = useStore();
  return useMutation({ mutationFn: () => publishDashboard(id), onSuccess: store });
}

export function useDeleteDashboard() {
  const ws = useWs();
  const client = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => deleteDashboard(id),
    onSuccess: (_, id) => {
      client.removeQueries({ queryKey: dashboardKeys.detail(ws.id, id) });
      void client.invalidateQueries({ queryKey: dashboardKeys.list(ws.id) });
    },
  });
}

/** SQL warehouses the caller holds CAN_USE on (listComputes kind sql_warehouse). */
export function useDashboardWarehouses(enabled = true) {
  const ws = useWs();
  return useQuery({ queryKey: dashboardKeys.warehouses(ws.id), queryFn: listWarehouses, enabled, staleTime: 60_000 });
}

/** The workspace's default chat endpoint for "Suggest a chart" (getAiFunctionSettings), or null. */
export function useChatDefault(enabled = true) {
  const ws = useWs();
  return useQuery({
    queryKey: dashboardKeys.aiSettings(ws.id),
    queryFn: async () => (await getAiFunctionSettings(ws.id)).chat_endpoint ?? null,
    enabled,
    staleTime: 5 * 60_000,
    retry: false,
  });
}

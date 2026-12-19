import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { deleteSyncedTable, refreshSyncedTable } from "@/lib/api/endpoints/oltp";
import { pollWhile } from "@/lib/api/polling";
import { refreshAfterWrite } from "@/lib/api/query-client";
import {
  createFeatureSpec,
  createOnlineTable,
  listFeatureSpecs,
  listOnlineTables,
  type CreateFeatureSpec,
  type CreateOnlineTable,
  type OnlineTable,
} from "./api";

// Query keys and hooks of online feature serving, per workspace. Online
// tables poll while a copy is being made.
export const featureKeys = {
  online: (ws: string) => ["ai", ws, "online-tables"] as const,
  specs: (ws: string) => ["ai", ws, "feature-specs"] as const,
};

function useWs(): string {
  return useWorkspaceRoute().workspace.id;
}

const copying = (t: OnlineTable) => t.state !== "ONLINE";

export function useOnlineTables() {
  const ws = useWs();
  return useQuery({
    queryKey: featureKeys.online(ws),
    queryFn: listOnlineTables,
    ...pollWhile<OnlineTable[]>((data) => Boolean(data?.some(copying))),
  });
}

function useOnlineWrite<V, R>(write: (vars: V) => Promise<R>) {
  const ws = useWs();
  const client = useQueryClient();
  return useMutation({ mutationFn: write, onSuccess: () => refreshAfterWrite(client, featureKeys.online(ws)) });
}

export function useCreateOnlineTable() {
  return useOnlineWrite((body: CreateOnlineTable) => createOnlineTable(body));
}

/** Queue a copy of the feature table's newest snapshot (TRIGGERED online tables). */
export function useRefreshOnlineTable() {
  return useOnlineWrite((syncedTableId: string) => refreshSyncedTable(syncedTableId));
}

/** Delete the online table's synced table (its Postgres table is dropped by a cleanup job). */
export function useUnpublishOnlineTable() {
  return useOnlineWrite((syncedTableId: string) => deleteSyncedTable(syncedTableId));
}

export function useFeatureSpecs() {
  const ws = useWs();
  return useQuery({ queryKey: featureKeys.specs(ws), queryFn: listFeatureSpecs });
}

export function useCreateFeatureSpec() {
  const ws = useWs();
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: CreateFeatureSpec) => createFeatureSpec(body),
    onSuccess: () => refreshAfterWrite(client, featureKeys.specs(ws)),
  });
}

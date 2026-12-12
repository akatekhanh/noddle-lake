import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import {
  createCompute,
  deleteCompute,
  getCompute,
  getComputeConnection,
  getComputePermissions,
  listComputes,
  listEngines,
  rotateComputeSecret,
  startCompute,
  stopCompute,
  updateCompute,
  updateComputePermissions,
  type Compute,
  type UpdateCompute,
} from "@/lib/api/endpoints/compute";
import { pollWhile } from "@/lib/api/polling";
import { useCurrentPrincipal } from "@/lib/api/queries";
import { refreshAfterWrite } from "@/lib/api/query-client";
import type { PermissionsChange, PermissionsList } from "@/lib/api/types";
import { isTransitioning } from "./model";

// Query keys and hooks of the compute area, per workspace. Lists and the
// detail poll every 2 s while a compute is starting or stopping.
export const computeKeys = {
  all: (ws: string) => ["compute", ws] as const,
  engines: (ws: string) => ["compute", ws, "engines"] as const,
  list: (ws: string) => ["compute", ws, "list"] as const,
  detail: (ws: string, id: string) => ["compute", ws, "detail", id] as const,
  connection: (ws: string, id: string) => ["compute", ws, "detail", id, "connection"] as const,
  acl: (ws: string, id: string) => ["compute", ws, "detail", id, "acl"] as const,
};

function useWs(): string {
  return useWorkspaceRoute().workspace.id;
}

export function useEngines() {
  const ws = useWs();
  return useQuery({ queryKey: computeKeys.engines(ws), queryFn: listEngines, staleTime: 5 * 60_000 });
}

export function useComputes() {
  const ws = useWs();
  return useQuery({
    queryKey: computeKeys.list(ws),
    queryFn: () => listComputes(),
    ...pollWhile<Compute[]>((data) => Boolean(data?.some(isTransitioning))),
  });
}

export function useCompute(id: string) {
  const ws = useWs();
  return useQuery({
    queryKey: computeKeys.detail(ws, id),
    queryFn: () => getCompute(id),
    ...pollWhile<Compute>((data) => Boolean(data && isTransitioning(data))),
  });
}

/**
 * Whether the caller's account is hybrid (serverless is never offered
 * there): CurrentPrincipal.deployment_mode, known to every caller.
 */
export function useIsHybridAccount(): boolean {
  return useCurrentPrincipal((me) => me.deployment_mode === "hybrid").data === true;
}

/** After any write to one compute: store it and refresh the list. */
function useComputeWrite<V>(write: (vars: V) => Promise<Compute>) {
  const ws = useWs();
  const client = useQueryClient();
  return useMutation({
    mutationFn: write,
    onSuccess: (compute) => {
      client.setQueryData(computeKeys.detail(ws, compute.id), compute);
      void refreshAfterWrite(client, computeKeys.list(ws));
    },
  });
}

export function useCreateCompute() {
  return useComputeWrite(createCompute);
}

export function useUpdateCompute(id: string) {
  return useComputeWrite((body: UpdateCompute) => updateCompute(id, body));
}

export function useStartCompute() {
  return useComputeWrite(startCompute);
}

export function useStopCompute() {
  return useComputeWrite(stopCompute);
}

export function useDeleteCompute() {
  const ws = useWs();
  const client = useQueryClient();
  return useMutation({
    mutationFn: deleteCompute,
    onSuccess: (_result, id) => {
      client.removeQueries({ queryKey: computeKeys.detail(ws, id) });
      void refreshAfterWrite(client, computeKeys.list(ws));
    },
  });
}

/** Connection settings of an attached compute (CAN_MANAGE). */
export function useConnection(id: string, enabled: boolean) {
  const ws = useWs();
  return useQuery({ queryKey: computeKeys.connection(ws, id), queryFn: () => getComputeConnection(id), enabled });
}

export function useRotateSecret(id: string) {
  return useMutation({ mutationFn: () => rotateComputeSecret(id) });
}

/** The compute ACL (needs CAN_MANAGE) and how the ACL panel writes it. */
export function useComputeAcl(id: string) {
  const ws = useWs();
  const client = useQueryClient();
  const acl = useQuery({ queryKey: computeKeys.acl(ws, id), queryFn: () => getComputePermissions(id) });
  const writer = {
    update: (changes: PermissionsChange[]) => updateComputePermissions(id, changes),
    onUpdated: (data: PermissionsList) => client.setQueryData(computeKeys.acl(ws, id), data),
  };
  return { acl, writer };
}


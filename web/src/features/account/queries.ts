import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  getAccountSummary,
  getDataPlanes,
  listAccountWorkspaces,
  listDataPlaneRegistrations,
  registerDataPlane,
  type RegisterDataPlane,
  updateDataPlaneAgents,
} from "@/lib/api/endpoints/account";
import { listSystemTables } from "@/lib/api/endpoints/audit";
import { addGroupMembers, createGroup, deleteGroup, getGroup, removeGroupMember, setGroupAccountAdmin } from "@/lib/api/endpoints/identity";
import { getMetastore, listMetastores, updateMetastore } from "@/lib/api/endpoints/metastores";
import { refreshAfterWrite } from "@/lib/api/query-client";
import { sharedKeys } from "@/lib/api/queries";
import type { ScimGroup, UpdateMetastore } from "@/lib/api/types";

// Account console hooks (ACCOUNT_ADMIN). Group lists share sharedKeys.groups
// with the principal pickers of both consoles.
export const accountKeys = {
  group: (id: string) => ["group", id] as const,
  dataPlanes: ["data-planes"] as const,
  systemTables: ["system-tables"] as const,
  dataPlaneRegistrations: ["data-plane-registrations"] as const,
  metastores: ["metastores"] as const,
  metastore: (id: string) => ["metastores", id] as const,
};

/** How often System tables refreshes its export state while the tab is visible. */
export const SYSTEM_TABLES_POLL_MS = 30_000;

/** How often Data planes refreshes while the tab is visible. */
export const DATA_PLANES_POLL_MS = 10_000;

export function useAccountWorkspaces() {
  return useQuery({ queryKey: sharedKeys.accountWorkspaces, queryFn: listAccountWorkspaces });
}

/** Polls while the browser tab is visible only (refetchIntervalInBackground false). */
export function useDataPlanes() {
  return useQuery({
    queryKey: accountKeys.dataPlanes,
    queryFn: getDataPlanes,
    refetchInterval: DATA_PLANES_POLL_MS,
    refetchIntervalInBackground: false,
  });
}

/** The system tables and their export state (listSystemTables); polls while the tab is visible. */
export function useSystemTables() {
  return useQuery({
    queryKey: accountKeys.systemTables,
    queryFn: listSystemTables,
    refetchInterval: SYSTEM_TABLES_POLL_MS,
    refetchIntervalInBackground: false,
  });
}

/** The calling account: mode, status, quotas and usage (getAccountSummary). */
export function useAccountSummary() {
  return useQuery({ queryKey: sharedKeys.accountSummary, queryFn: getAccountSummary });
}

/** The account's data planes with registered agents; polls with the agents list while visible. */
export function useDataPlaneRegistrations(enabled = true) {
  return useQuery({
    queryKey: accountKeys.dataPlaneRegistrations,
    queryFn: listDataPlaneRegistrations,
    enabled,
    refetchInterval: DATA_PLANES_POLL_MS,
    refetchIntervalInBackground: false,
  });
}

export function useRegisterDataPlane() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: RegisterDataPlane) => registerDataPlane(body),
    onSuccess: () => refreshAfterWrite(client, accountKeys.dataPlaneRegistrations),
  });
}

export function useUpdateDataPlaneAgents(id: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (change: { add?: string[]; revoke?: string[] }) => updateDataPlaneAgents(id, change),
    onSuccess: () => refreshAfterWrite(client, accountKeys.dataPlaneRegistrations),
  });
}

export function useMetastores() {
  return useQuery({ queryKey: accountKeys.metastores, queryFn: listMetastores });
}

export function useMetastore(id: string | null) {
  return useQuery({ queryKey: accountKeys.metastore(id ?? ""), queryFn: () => getMetastore(id!), enabled: id !== null });
}

export function useUpdateMetastore(id: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (change: UpdateMetastore) => updateMetastore(id, change),
    onSuccess: (metastore) => {
      client.setQueryData(accountKeys.metastore(id), metastore);
      return refreshAfterWrite(client, accountKeys.metastores);
    },
  });
}

export function useGroup(id: string | null) {
  return useQuery({ queryKey: accountKeys.group(id ?? ""), queryFn: () => getGroup(id!), enabled: id !== null });
}

function useGroupWrite<V>(write: (vars: V) => Promise<ScimGroup>) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: write,
    onSuccess: (group) => {
      client.setQueryData(accountKeys.group(group.id), group);
      return refreshAfterWrite(client, sharedKeys.groups);
    },
  });
}

export function useCreateGroup() {
  return useGroupWrite((name: string) => createGroup(name));
}

export function useAddGroupMembers(id: string) {
  return useGroupWrite((names: string[]) => addGroupMembers(id, names));
}

export function useRemoveGroupMember(id: string) {
  return useGroupWrite((name: string) => removeGroupMember(id, name));
}

/** Gives or removes the group's account_admin role; the caller may be a member, so its admin flag is refetched. */
export function useSetGroupAccountAdmin(id: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (admin: boolean) => setGroupAccountAdmin(id, admin),
    onSuccess: (group) => {
      client.setQueryData(accountKeys.group(group.id), group);
      void client.invalidateQueries({ queryKey: sharedKeys.me });
      return refreshAfterWrite(client, sharedKeys.groups);
    },
  });
}

export function useDeleteGroup() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => deleteGroup(id),
    onSuccess: (_data, id) => {
      client.removeQueries({ queryKey: accountKeys.group(id) });
      return refreshAfterWrite(client, sharedKeys.groups);
    },
  });
}

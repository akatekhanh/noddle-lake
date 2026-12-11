import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { getDataPlanes, listAccountWorkspaces } from "@/lib/api/endpoints/account";
import { addGroupMembers, createGroup, deleteGroup, getGroup, removeGroupMember } from "@/lib/api/endpoints/identity";
import { refreshAfterWrite } from "@/lib/api/query-client";
import { sharedKeys } from "@/lib/api/queries";
import type { ScimGroup } from "@/lib/api/types";

// Account console hooks (ACCOUNT_ADMIN). Group lists share sharedKeys.groups
// with the principal pickers of both consoles.
export const accountKeys = {
  group: (id: string) => ["group", id] as const,
  dataPlanes: ["data-planes"] as const,
};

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

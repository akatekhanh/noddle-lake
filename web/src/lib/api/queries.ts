import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { refreshAfterWrite } from "./query-client";
import { createWorkspace, getCurrentPrincipal, listGroups, listWorkspaces } from "./endpoints/workspaces";
import type { CurrentPrincipal } from "./types";

// Query hooks shared by both consoles (all account-level calls). Area hooks
// live next to the area (e.g. src/features/catalog/queries.ts).
export const sharedKeys = {
  workspaces: ["workspaces"] as const,
  groups: ["groups"] as const,
  me: ["me"] as const,
  accountWorkspaces: ["account-workspaces"] as const,
  /** getAccountSummary: mode, status, quotas and usage of the calling account. */
  accountSummary: ["account-summary"] as const,
};

/** The workspaces the caller is a MEMBER of, by name. */
export function useWorkspaces() {
  return useQuery({ queryKey: sharedKeys.workspaces, queryFn: listWorkspaces });
}

export function useGroups() {
  return useQuery({ queryKey: sharedKeys.groups, queryFn: listGroups, staleTime: 5 * 60_000 });
}

/**
 * The caller (getCurrentPrincipal): account admin flag and its workspaces
 * with levels. Decides the landing page, the console guards and the switcher.
 */
export function useCurrentPrincipal<T = CurrentPrincipal>(select?: (me: CurrentPrincipal) => T) {
  return useQuery({ queryKey: sharedKeys.me, queryFn: getCurrentPrincipal, staleTime: 60_000, select });
}

/** Whether the caller is an ACCOUNT_ADMIN. */
export function useIsAccountAdmin() {
  return useCurrentPrincipal((me) => me.account_admin);
}

export function useCreateWorkspace() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ name, dataPlaneId }: { name: string; dataPlaneId?: string }) => createWorkspace(name, dataPlaneId),
    // Usage counts change on success and may be stale after a quota refusal.
    onSettled: () =>
      Promise.all([
        refreshAfterWrite(client, sharedKeys.workspaces),
        refreshAfterWrite(client, sharedKeys.me),
        refreshAfterWrite(client, sharedKeys.accountWorkspaces),
        refreshAfterWrite(client, sharedKeys.accountSummary),
      ]),
  });
}

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { listAccountWorkspaceMembers } from "@/lib/api/endpoints/account";
import { listWorkspaceMembers, updateWorkspaceMembers } from "@/lib/api/endpoints/workspaces";
import { sharedKeys } from "@/lib/api/queries";
import type { PermissionsChange } from "@/lib/api/types";

/**
 * Which operation lists the members: the workspace's own (needs MEMBER of
 * it) or the account console's (needs ACCOUNT_ADMIN, any workspace).
 */
export type MembersView = "workspace" | "account";

const VIEWS: MembersView[] = ["workspace", "account"];

export const memberKeys = {
  of: (workspaceId: string, view: MembersView = "workspace") => ["workspace-members", view, workspaceId] as const,
};

/** Explicit member rows of one workspace, through the given view. */
export function useWorkspaceMembers(workspaceId: string | undefined, view: MembersView = "workspace") {
  return useQuery({
    queryKey: memberKeys.of(workspaceId ?? "", view),
    queryFn: () => (view === "account" ? listAccountWorkspaceMembers(workspaceId!) : listWorkspaceMembers(workspaceId!)),
    enabled: Boolean(workspaceId),
  });
}

/** Needs WORKSPACE_ADMIN of the workspace (account admins hold it everywhere). */
export function useUpdateWorkspaceMembers(workspaceId: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (changes: PermissionsChange[]) => updateWorkspaceMembers(workspaceId, changes),
    onSuccess: (data) => {
      // Both views list the same rows; the change returns them.
      for (const view of VIEWS) client.setQueryData(memberKeys.of(workspaceId, view), data);
      void client.invalidateQueries({ queryKey: sharedKeys.accountWorkspaces });
      void client.invalidateQueries({ queryKey: sharedKeys.me });
    },
  });
}

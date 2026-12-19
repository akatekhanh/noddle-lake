import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { getEffectivePermissions, getPermissions, updatePermissions } from "@/lib/api/endpoints/permissions";
import type { PermissionsChange, SecurableType } from "@/lib/api/types";
import { holdsPrivilege } from "./privileges";

export const permissionKeys = {
  of: (type: SecurableType, name: string) => ["permissions", type, name] as const,
  effectiveAll: (type: SecurableType, name: string) => ["effective-permissions", type, name] as const,
  /** principal "" = the caller. */
  effective: (type: SecurableType, name: string, principal: string) => ["effective-permissions", type, name, principal] as const,
};

export function usePermissions(type: SecurableType, name: string) {
  return useQuery({ queryKey: permissionKeys.of(type, name), queryFn: () => getPermissions(type, name) });
}

/** Effective privileges with their sources; `principal` "" (default) is the caller. */
export function useEffectivePermissions(type: SecurableType, name: string, principal = "", enabled = true) {
  return useQuery({
    queryKey: permissionKeys.effective(type, name, principal),
    queryFn: () => getEffectivePermissions(type, name, principal || undefined),
    enabled,
  });
}

/**
 * Whether the caller effectively holds `privilege` (decides which actions to
 * show; the server checks every call). False while loading or on error.
 */
export function useHolds(type: SecurableType, name: string, privilege: string): boolean {
  return useHoldsCheck(type, name, privilege).holds;
}

/**
 * useHolds for a gated action: `checking` while the answer is pending, so
 * the action shows "Checking your access..." instead of a missing privilege
 * (GatedButton's `checking`). A failed call settles as not held.
 */
export function useHoldsCheck(type: SecurableType, name: string, privilege: string): { holds: boolean; checking: boolean } {
  const effective = useEffectivePermissions(type, name, "", name !== "");
  return { holds: holdsPrivilege(effective.data, privilege), checking: name !== "" && effective.isPending };
}

export function useUpdatePermissions(type: SecurableType, name: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (changes: PermissionsChange[]) => updatePermissions(type, name, changes),
    onSuccess: (data) => {
      client.setQueryData(permissionKeys.of(type, name), data);
      void client.invalidateQueries({ queryKey: permissionKeys.effectiveAll(type, name) });
    },
  });
}

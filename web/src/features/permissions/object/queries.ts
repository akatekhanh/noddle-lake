import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  getObjectPermissionLevels,
  getObjectPermissions,
  setObjectPermissions,
  updateObjectPermissions,
} from "@/lib/api/endpoints/object-permissions";
import type { ObjectAclUpdate, PermissionObjectType } from "@/lib/api/types";

export type ObjectTarget = { objectType: PermissionObjectType; objectId: string };

export const objectPermissionKeys = {
  acl: ({ objectType, objectId }: ObjectTarget) => ["object-permissions", objectType, objectId] as const,
  levels: (objectType: PermissionObjectType) => ["object-permission-levels", objectType] as const,
};

export function useObjectPermissions(target: ObjectTarget, enabled = true) {
  return useQuery({ queryKey: objectPermissionKeys.acl(target), queryFn: () => getObjectPermissions(target), enabled });
}

/** Levels are per type; the first object asked about answers for all. */
export function useObjectPermissionLevels(target: ObjectTarget, enabled = true) {
  return useQuery({
    queryKey: objectPermissionKeys.levels(target.objectType),
    queryFn: () => getObjectPermissionLevels(target),
    staleTime: 10 * 60_000,
    enabled,
  });
}

/** mode "add" is PATCH (adds only); "replace" is PUT (the body becomes every direct entry). */
export function useWriteObjectPermissions(target: ObjectTarget) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ mode, body }: { mode: "add" | "replace"; body: ObjectAclUpdate }) =>
      mode === "add" ? updateObjectPermissions(target, body) : setObjectPermissions(target, body),
    onSuccess: (acl) => client.setQueryData(objectPermissionKeys.acl(target), acl),
  });
}

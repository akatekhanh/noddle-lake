import { http, unwrap } from "../client";
import type { paths } from "../schema";
import type { EffectivePermissions, PermissionsChange, PermissionsList, SecurableType } from "../types";

// Direct grants on a securable. Callers holding MANAGE see every grant;
// others see only their own (openapi getPermissions).

type PathType = NonNullable<paths["/2.1/unity-catalog/permissions/{securable_type}/{full_name}"]["get"]["parameters"]["path"]>["securable_type"];

/**
 * The API path type of a business-spec securable: storage and service
 * credentials share `credential` (the UC credentials namespace). `connection`
 * is not in the contract's SecurableType enum yet (reported); it is sent as is.
 */
export function pathType(type: SecurableType): PathType {
  if (type === "storage_credential" || type === "service_credential") return "credential";
  return type as PathType;
}

export async function getPermissions(type: SecurableType, fullName: string): Promise<PermissionsList> {
  return unwrap(
    await http().GET("/2.1/unity-catalog/permissions/{securable_type}/{full_name}", {
      params: { path: { securable_type: pathType(type), full_name: fullName } },
    }),
  );
}

export async function updatePermissions(
  type: SecurableType,
  fullName: string,
  changes: PermissionsChange[],
): Promise<PermissionsList> {
  return unwrap(
    await http().PATCH("/2.1/unity-catalog/permissions/{securable_type}/{full_name}", {
      params: { path: { securable_type: pathType(type), full_name: fullName } },
      body: { changes },
    }),
  );
}

/**
 * Effective privileges of `principal` (absent = the caller) on a securable,
 * each with its sources. Asking about someone else needs MANAGE.
 */
export async function getEffectivePermissions(type: SecurableType, fullName: string, principal?: string): Promise<EffectivePermissions> {
  return unwrap(
    await http().GET("/2.1/unity-catalog/effective-permissions/{securable_type}/{full_name}", {
      params: { path: { securable_type: pathType(type), full_name: fullName }, query: principal ? { principal } : {} },
    }),
  );
}

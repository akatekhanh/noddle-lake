import { http, unwrap } from "../client";
import type { EffectivePermissions, PermissionsChange, PermissionsList, SecurableType } from "../types";

// Direct grants on a securable. Callers holding MANAGE see every grant;
// others see only their own (openapi getPermissions).

export async function getPermissions(type: SecurableType, fullName: string): Promise<PermissionsList> {
  return unwrap(
    await http().GET("/2.1/unity-catalog/permissions/{securable_type}/{full_name}", {
      params: { path: { securable_type: type, full_name: fullName } },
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
      params: { path: { securable_type: type, full_name: fullName } },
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
      params: { path: { securable_type: type, full_name: fullName }, query: principal ? { principal } : {} },
    }),
  );
}

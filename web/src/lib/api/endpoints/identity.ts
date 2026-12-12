import { accountLevel, http } from "../client";
import { ApiError } from "../errors";
import type { AccountRole, ScimGroup, ScimPatchOp } from "../types";

// SCIM groups (account level). SCIM answers errors as {status, detail}; they
// are turned into the console's ApiError so every error renders the same way.

export const PATCH_OP = "urn:ietf:params:scim:api:messages:2.0:PatchOp";
const GROUP = "urn:ietf:params:scim:schemas:core:2.0:Group";

type ScimResult<T> = { data?: T; error?: unknown; response: Response };

export function unwrapScim<T>(result: ScimResult<T>): T {
  if (result.error !== undefined || !result.response.ok) {
    const body = (result.error ?? {}) as { detail?: unknown };
    throw new ApiError(result.response.status, typeof body.detail === "string" ? { message: body.detail } : result.error);
  }
  return result.data as T;
}

export async function getGroup(id: string): Promise<ScimGroup> {
  return unwrapScim(await http().GET("/2.0/preview/scim/v2/Groups/{id}", { params: { path: { id } }, ...accountLevel }));
}

export async function createGroup(displayName: string): Promise<ScimGroup> {
  return unwrapScim(
    await http().POST("/2.0/preview/scim/v2/Groups", { body: { schemas: [GROUP], displayName, members: [] }, ...accountLevel }),
  );
}

async function patchGroup(id: string, operations: ScimPatchOp["Operations"]): Promise<ScimGroup> {
  return unwrapScim(
    await http().PATCH("/2.0/preview/scim/v2/Groups/{id}", {
      params: { path: { id } },
      body: { schemas: [PATCH_OP], Operations: operations },
      ...accountLevel,
    }),
  );
}

export function addGroupMembers(id: string, names: string[]): Promise<ScimGroup> {
  return patchGroup(id, [{ op: "add", path: "members", value: names.map((value) => ({ value })) }]);
}

export function removeGroupMember(id: string, name: string): Promise<ScimGroup> {
  return patchGroup(id, [{ op: "remove", path: `members[value eq ${JSON.stringify(name)}]` }]);
}

/** The only account-level role (ScimUser/ScimServicePrincipal/ScimGroup roles). */
export const ACCOUNT_ADMIN: AccountRole = "account_admin";

/**
 * The SCIM PatchOp that gives (`admin` true) or removes the account_admin
 * role (business-spec actors.account_admin) on a user, service principal or
 * group. Only an ACCOUNT_ADMIN may send it; removing the last account admin
 * is FAILED_PRECONDITION.
 */
export function accountAdminPatch(admin: boolean): ScimPatchOp {
  return { schemas: [PATCH_OP], Operations: [{ op: admin ? "add" : "remove", path: "roles", value: [{ value: ACCOUNT_ADMIN }] }] };
}

export function setGroupAccountAdmin(id: string, admin: boolean): Promise<ScimGroup> {
  return patchGroup(id, accountAdminPatch(admin).Operations);
}

export async function deleteGroup(id: string): Promise<void> {
  const result = await http().DELETE("/2.0/preview/scim/v2/Groups/{id}", { params: { path: { id } }, ...accountLevel });
  unwrapScim(result);
}

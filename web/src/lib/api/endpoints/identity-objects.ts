import { accountLevel, fetchAllScim, http, unwrap } from "../client";
import type { RuleSet, ScimPatchOp, ScimServicePrincipal, ScimUser, ServicePrincipalSecret } from "../types";
import { accountAdminPatch, PATCH_OP, unwrapScim } from "./identity";

// Phase 9 identities (business-spec identity_objects): SCIM users and
// service principals, service-principal OAuth secrets and the rule sets
// that hold roles on groups and service principals. All account level.

/** A SCIM PatchOp that sets `active` (deactivating refuses the identity's tokens at once). */
function activePatch(active: boolean): ScimPatchOp {
  return { schemas: [PATCH_OP], Operations: [{ op: "replace", path: "active", value: active }] };
}

export function listUsers(): Promise<ScimUser[]> {
  return fetchAllScim((startIndex) =>
    http()
      .GET("/2.0/preview/scim/v2/Users", { params: { query: { count: 500, startIndex } }, ...accountLevel })
      .then(unwrapScim),
  );
}

export async function createUser(userName: string, displayName?: string): Promise<ScimUser> {
  return unwrapScim(
    await http().POST("/2.0/preview/scim/v2/Users", { body: { userName, displayName: displayName || userName, active: true }, ...accountLevel }),
  );
}

/** Deactivating refuses the user's tokens at once; grants and ownerships stay. */
export async function setUserActive(id: string, active: boolean): Promise<ScimUser> {
  return unwrapScim(
    await http().PATCH("/2.0/preview/scim/v2/Users/{id}", { params: { path: { id } }, body: activePatch(active), ...accountLevel }),
  );
}

/** Gives or removes the user's account_admin role (accountAdminPatch). */
export async function setUserAccountAdmin(id: string, admin: boolean): Promise<ScimUser> {
  return unwrapScim(
    await http().PATCH("/2.0/preview/scim/v2/Users/{id}", { params: { path: { id } }, body: accountAdminPatch(admin), ...accountLevel }),
  );
}

export function listServicePrincipals(): Promise<ScimServicePrincipal[]> {
  return fetchAllScim((startIndex) =>
    http()
      .GET("/2.0/preview/scim/v2/ServicePrincipals", { params: { query: { count: 500, startIndex } }, ...accountLevel })
      .then(unwrapScim),
  );
}

export async function getServicePrincipal(id: string): Promise<ScimServicePrincipal> {
  return unwrapScim(await http().GET("/2.0/preview/scim/v2/ServicePrincipals/{id}", { params: { path: { id } }, ...accountLevel }));
}

export async function createServicePrincipal(displayName: string): Promise<ScimServicePrincipal> {
  return unwrapScim(await http().POST("/2.0/preview/scim/v2/ServicePrincipals", { body: { displayName, active: true }, ...accountLevel }));
}

export async function setServicePrincipalActive(id: string, active: boolean): Promise<ScimServicePrincipal> {
  return unwrapScim(
    await http().PATCH("/2.0/preview/scim/v2/ServicePrincipals/{id}", { params: { path: { id } }, body: activePatch(active), ...accountLevel }),
  );
}

/** Gives or removes the service principal's account_admin role (accountAdminPatch). */
export async function setServicePrincipalAccountAdmin(id: string, admin: boolean): Promise<ScimServicePrincipal> {
  return unwrapScim(
    await http().PATCH("/2.0/preview/scim/v2/ServicePrincipals/{id}", {
      params: { path: { id } },
      body: accountAdminPatch(admin),
      ...accountLevel,
    }),
  );
}

/** Secrets without their values (SERVICE_PRINCIPAL_MANAGER). */
export async function listServicePrincipalSecrets(id: string): Promise<ServicePrincipalSecret[]> {
  const data = unwrap(await http().GET("/1.0/lake/service-principals/{id}/secrets", { params: { path: { id } }, ...accountLevel }));
  return data.secrets ?? [];
}

/** A new OAuth client secret; its value is in this response only. */
export async function createServicePrincipalSecret(id: string): Promise<ServicePrincipalSecret> {
  return unwrap(await http().POST("/1.0/lake/service-principals/{id}/secrets", { params: { path: { id } }, ...accountLevel }));
}

export async function deleteServicePrincipalSecret(id: string, secretId: string): Promise<void> {
  const result = await http().DELETE("/1.0/lake/service-principals/{id}/secrets/{secret_id}", {
    params: { path: { id, secret_id: secretId } },
    ...accountLevel,
  });
  unwrap(result);
}

/** Rule-set names of the identities that have one (getRuleSet). */
export const ruleSetName = {
  group: (accountId: string, groupId: string) => `accounts/${accountId}/groups/${groupId}/ruleSets/default`,
  servicePrincipal: (accountId: string, applicationId: string) =>
    `accounts/${accountId}/servicePrincipals/${applicationId}/ruleSets/default`,
};

export async function getRuleSet(name: string): Promise<RuleSet> {
  return unwrap(await http().GET("/1.0/lake/access-control/rule-sets", { params: { query: { name } }, ...accountLevel }));
}

/** Replaces grant_rules when `etag` still matches; a stale etag is a 409. */
export async function updateRuleSet(ruleSet: RuleSet): Promise<RuleSet> {
  return unwrap(await http().PUT("/1.0/lake/access-control/rule-sets", { body: ruleSet, ...accountLevel }));
}

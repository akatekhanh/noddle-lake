import { gatewayRequest } from "@/lib/gateway/request";
import { http, unwrap } from "../client";
import type { AssignmentEntitlement, ComputePolicy, PersonalAccessToken, SecretKey, SecretScope, WorkspaceAssignment } from "../types";

// Workspace settings (phase 9): assignments with entitlements, compute
// policies, secret scopes and their secrets, personal access tokens. Calls
// carry the route's workspace.

export async function listWorkspaceAssignments(workspaceId: string): Promise<WorkspaceAssignment[]> {
  const data = unwrap(await http().GET("/1.0/lake/workspaces/{id}/assignments", { params: { path: { id: workspaceId } } }));
  return data.assignments ?? [];
}

/** Replaces the principal's direct entitlements (WORKSPACE_ADMIN makes it an admin). */
export async function setWorkspaceAssignment(
  workspaceId: string,
  principal: string,
  entitlements: AssignmentEntitlement[],
): Promise<WorkspaceAssignment> {
  return unwrap(
    await http().PUT("/1.0/lake/workspaces/{id}/assignments/{principal}", {
      params: { path: { id: workspaceId, principal } },
      body: { entitlements },
    }),
  );
}

export async function deleteWorkspaceAssignment(workspaceId: string, principal: string): Promise<void> {
  unwrap(await http().DELETE("/1.0/lake/workspaces/{id}/assignments/{principal}", { params: { path: { id: workspaceId, principal } } }));
}

export async function listComputePolicies(): Promise<ComputePolicy[]> {
  const data = unwrap(await http().GET("/1.0/lake/compute-policies"));
  return data.items ?? [];
}

export async function createComputePolicy(body: ComputePolicy): Promise<ComputePolicy> {
  return unwrap(await http().POST("/1.0/lake/compute-policies", { body }));
}

/** Replaces a policy's limits (workspace admins); computes under it are checked on their next start or resize. */
export async function updateComputePolicy(id: string, body: ComputePolicy): Promise<ComputePolicy> {
  return unwrap(await http().PATCH("/1.0/lake/compute-policies/{id}", { params: { path: { id } }, body }));
}

export async function deleteComputePolicy(id: string): Promise<void> {
  unwrap(await http().DELETE("/1.0/lake/compute-policies/{id}", { params: { path: { id } } }));
}

export async function listSecretScopes(): Promise<SecretScope[]> {
  const data = unwrap(await http().GET("/1.0/lake/secret-scopes"));
  return data.items ?? [];
}

export async function createSecretScope(name: string): Promise<SecretScope> {
  return unwrap(await http().POST("/1.0/lake/secret-scopes", { body: { name } }));
}

export async function deleteSecretScope(id: string): Promise<void> {
  unwrap(await http().DELETE("/1.0/lake/secret-scopes/{id}", { params: { path: { id } } }));
}

/** Keys and update times; values never leave the data plane. */
export async function listSecrets(scopeId: string): Promise<SecretKey[]> {
  const data = unwrap(await http().GET("/1.0/lake/secret-scopes/{id}/secrets", { params: { path: { id: scopeId } } }));
  return data.secrets ?? [];
}

function secretsPath(scopeId: string): string {
  return `/1.0/lake/secret-scopes/${encodeURIComponent(scopeId)}/secrets`;
}

/**
 * Write-only (WRITE on the scope): the value goes straight to the data
 * plane's query gateway with the workspace's data token, never through the
 * control plane, and is never read back.
 */
export async function putSecret(workspace: string, scopeId: string, key: string, value: string): Promise<void> {
  await gatewayRequest<void>(workspace, secretsPath(scopeId), { method: "PUT", body: { key, value } });
}

/** Deletes one secret from the data plane (WRITE on the scope). */
export async function deleteSecret(workspace: string, scopeId: string, key: string): Promise<void> {
  await gatewayRequest<void>(workspace, `${secretsPath(scopeId)}/${encodeURIComponent(key)}`, { method: "DELETE" });
}

/** The caller's tokens; with CAN_MANAGE on tokens, everyone's. Never values. */
export async function listTokens(): Promise<PersonalAccessToken[]> {
  const data = unwrap(await http().GET("/1.0/lake/tokens"));
  return data.tokens ?? [];
}

/** A new token; token_value is in this response only. */
export async function createToken(body: { comment?: string; lifetime_seconds?: number }): Promise<PersonalAccessToken> {
  return unwrap(await http().POST("/1.0/lake/tokens", { body }));
}

export async function revokeToken(id: string): Promise<void> {
  unwrap(await http().DELETE("/1.0/lake/tokens/{id}", { params: { path: { id } } }));
}

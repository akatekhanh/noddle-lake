import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { refreshAfterWrite } from "@/lib/api/query-client";
import {
  createComputePolicy,
  createSecretScope,
  createToken,
  deleteComputePolicy,
  deleteSecret,
  deleteSecretScope,
  deleteWorkspaceAssignment,
  listComputePolicies,
  listSecrets,
  listSecretScopes,
  listTokens,
  listWorkspaceAssignments,
  putSecret,
  revokeToken,
  setWorkspaceAssignment,
  updateComputePolicy,
} from "@/lib/api/endpoints/workspace-settings";
import type { AssignmentEntitlement, ComputePolicy } from "@/lib/api/types";

// Workspace settings hooks (phase 9). Keys carry the workspace id where the
// call names it; the rest are per route workspace.
export const settingsKeys = {
  assignments: (workspaceId: string) => ["assignments", workspaceId] as const,
  computePolicies: (workspaceId: string) => ["compute-policies", workspaceId] as const,
  secretScopes: (workspaceId: string) => ["secret-scopes", workspaceId] as const,
  secrets: (scopeId: string) => ["secret-scopes", "keys", scopeId] as const,
  tokens: (workspaceId: string) => ["tokens", workspaceId] as const,
};

export function useAssignments(workspaceId: string, enabled = true) {
  return useQuery({ queryKey: settingsKeys.assignments(workspaceId), queryFn: () => listWorkspaceAssignments(workspaceId), enabled });
}

export function useSetAssignment(workspaceId: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ principal, entitlements }: { principal: string; entitlements: AssignmentEntitlement[] }) =>
      setWorkspaceAssignment(workspaceId, principal, entitlements),
    // Effective entitlements of group members may change too: reload the list.
    onSuccess: () => refreshAfterWrite(client, settingsKeys.assignments(workspaceId)),
  });
}

export function useDeleteAssignment(workspaceId: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (principal: string) => deleteWorkspaceAssignment(workspaceId, principal),
    onSuccess: () => refreshAfterWrite(client, settingsKeys.assignments(workspaceId)),
  });
}

export function useComputePolicies(workspaceId: string) {
  return useQuery({ queryKey: settingsKeys.computePolicies(workspaceId), queryFn: listComputePolicies });
}

export function useCreateComputePolicy(workspaceId: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (policy: ComputePolicy) => createComputePolicy(policy),
    onSuccess: () => refreshAfterWrite(client, settingsKeys.computePolicies(workspaceId)),
  });
}

export function useUpdateComputePolicy(workspaceId: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ id, policy }: { id: string; policy: ComputePolicy }) => updateComputePolicy(id, policy),
    onSuccess: () => refreshAfterWrite(client, settingsKeys.computePolicies(workspaceId)),
  });
}

export function useDeleteComputePolicy(workspaceId: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => deleteComputePolicy(id),
    onSuccess: () => refreshAfterWrite(client, settingsKeys.computePolicies(workspaceId)),
  });
}

export function useSecretScopes(workspaceId: string) {
  return useQuery({ queryKey: settingsKeys.secretScopes(workspaceId), queryFn: listSecretScopes });
}

export function useCreateSecretScope(workspaceId: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (name: string) => createSecretScope(name),
    onSuccess: () => refreshAfterWrite(client, settingsKeys.secretScopes(workspaceId)),
  });
}

export function useDeleteSecretScope(workspaceId: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => deleteSecretScope(id),
    onSuccess: () => refreshAfterWrite(client, settingsKeys.secretScopes(workspaceId)),
  });
}

export function useSecrets(scopeId: string | null) {
  return useQuery({ queryKey: settingsKeys.secrets(scopeId ?? ""), queryFn: () => listSecrets(scopeId!), enabled: scopeId !== null });
}

/** Write-only: the value goes to the data plane and is dropped; only the key list is refreshed. */
export function usePutSecret(workspaceId: string, scopeId: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ key, value }: { key: string; value: string }) => putSecret(workspaceId, scopeId, key, value),
    onSuccess: () => refreshAfterWrite(client, settingsKeys.secrets(scopeId)),
  });
}

export function useDeleteSecret(workspaceId: string, scopeId: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (key: string) => deleteSecret(workspaceId, scopeId, key),
    onSuccess: () => refreshAfterWrite(client, settingsKeys.secrets(scopeId)),
  });
}

export function useTokens(workspaceId: string) {
  return useQuery({ queryKey: settingsKeys.tokens(workspaceId), queryFn: listTokens });
}

/** The created token (with its value) lives only in this mutation's data. */
export function useCreateToken(workspaceId: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: { comment?: string; lifetime_seconds?: number }) => createToken(body),
    onSuccess: () => refreshAfterWrite(client, settingsKeys.tokens(workspaceId)),
  });
}

export function useRevokeToken(workspaceId: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => revokeToken(id),
    onSuccess: () => refreshAfterWrite(client, settingsKeys.tokens(workspaceId)),
  });
}

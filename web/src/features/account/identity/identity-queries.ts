import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  createServicePrincipal,
  createServicePrincipalSecret,
  createUser,
  deleteServicePrincipalSecret,
  getRuleSet,
  getServicePrincipal,
  listServicePrincipals,
  listServicePrincipalSecrets,
  listUsers,
  setServicePrincipalAccountAdmin,
  setServicePrincipalActive,
  setUserAccountAdmin,
  setUserActive,
  updateRuleSet,
} from "@/lib/api/endpoints/identity-objects";
import { sharedKeys } from "@/lib/api/queries";
import { refreshAfterWrite } from "@/lib/api/query-client";
import type { RuleSet } from "@/lib/api/types";

// Phase 9 identity hooks: users, service principals, their secrets and the
// rule sets that hold roles on groups and service principals.
export const identityKeys = {
  users: ["scim-users"] as const,
  servicePrincipals: ["scim-service-principals"] as const,
  servicePrincipal: (id: string) => ["scim-service-principals", id] as const,
  secrets: (id: string) => ["sp-secrets", id] as const,
  ruleSet: (name: string) => ["rule-set", name] as const,
};

export function useUsers() {
  return useQuery({ queryKey: identityKeys.users, queryFn: listUsers });
}

export function useCreateUser() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ userName, displayName }: { userName: string; displayName?: string }) => createUser(userName, displayName),
    onSuccess: () => refreshAfterWrite(client, identityKeys.users),
  });
}

export function useSetUserActive() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ id, active }: { id: string; active: boolean }) => setUserActive(id, active),
    onSuccess: () => refreshAfterWrite(client, identityKeys.users),
  });
}

/** Gives or removes a user's account_admin role; the caller's own admin flag may change with it. */
export function useSetUserAccountAdmin() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ id, admin }: { id: string; admin: boolean }) => setUserAccountAdmin(id, admin),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: sharedKeys.me });
      return refreshAfterWrite(client, identityKeys.users);
    },
  });
}

export function useServicePrincipals() {
  return useQuery({ queryKey: identityKeys.servicePrincipals, queryFn: listServicePrincipals });
}

export function useServicePrincipal(id: string | null) {
  return useQuery({ queryKey: identityKeys.servicePrincipal(id ?? ""), queryFn: () => getServicePrincipal(id!), enabled: id !== null });
}

export function useCreateServicePrincipal() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (displayName: string) => createServicePrincipal(displayName),
    onSuccess: () => refreshAfterWrite(client, identityKeys.servicePrincipals),
  });
}

export function useSetServicePrincipalActive(id: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (active: boolean) => setServicePrincipalActive(id, active),
    onSuccess: (sp) => {
      client.setQueryData(identityKeys.servicePrincipal(id), sp);
      return refreshAfterWrite(client, identityKeys.servicePrincipals);
    },
  });
}

export function useSetServicePrincipalAccountAdmin(id: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (admin: boolean) => setServicePrincipalAccountAdmin(id, admin),
    onSuccess: (sp) => {
      client.setQueryData(identityKeys.servicePrincipal(id), sp);
      void client.invalidateQueries({ queryKey: sharedKeys.me });
      return refreshAfterWrite(client, identityKeys.servicePrincipals);
    },
  });
}

export function useServicePrincipalSecrets(id: string, enabled = true) {
  return useQuery({ queryKey: identityKeys.secrets(id), queryFn: () => listServicePrincipalSecrets(id), enabled });
}

/** The created secret (with its value) lives only in this mutation's data; nothing caches it. */
export function useCreateServicePrincipalSecret(id: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: () => createServicePrincipalSecret(id),
    onSuccess: () => refreshAfterWrite(client, identityKeys.secrets(id)),
  });
}

export function useDeleteServicePrincipalSecret(id: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (secretId: string) => deleteServicePrincipalSecret(id, secretId),
    onSuccess: () => refreshAfterWrite(client, identityKeys.secrets(id)),
  });
}

export function useRuleSet(name: string | null) {
  return useQuery({ queryKey: identityKeys.ruleSet(name ?? ""), queryFn: () => getRuleSet(name!), enabled: name !== null });
}

/**
 * Read-modify-write of a rule set: `change` runs on the rule set as last
 * read and the PUT carries its etag. A 409 means someone changed it since;
 * the caller refetches and lets the user apply the change again.
 */
export function useUpdateRuleSet(name: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ current, change }: { current: RuleSet; change: (rules: RuleSet["grant_rules"]) => RuleSet["grant_rules"] }) =>
      updateRuleSet({ name: current.name, etag: current.etag, grant_rules: change(current.grant_rules) }),
    onSuccess: (ruleSet) => client.setQueryData(identityKeys.ruleSet(name), ruleSet),
    onError: () => client.invalidateQueries({ queryKey: identityKeys.ruleSet(name) }),
  });
}

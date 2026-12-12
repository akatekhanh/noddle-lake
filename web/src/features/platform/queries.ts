import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { createAccount, getAccount, getPlatformPrincipal, listAccounts, updateAccount } from "@/lib/api/endpoints/platform";
import { refreshAfterWrite } from "@/lib/api/query-client";
import type { AccountStatus, CreateAccount, UpdateAccount } from "@/lib/api/types";

// Platform console hooks (PLATFORM_ADMIN): accounts as records only.
export const platformKeys = {
  accounts: ["platform", "accounts"] as const,
  accountList: (status: AccountStatus | null) => ["platform", "accounts", "list", status ?? "all"] as const,
  account: (id: string) => ["platform", "accounts", "one", id] as const,
  me: ["platform", "me"] as const,
};

/** The signed-in platform principal (getPlatformPrincipal); no retry, a refusal is final. */
export function usePlatformPrincipal() {
  return useQuery({ queryKey: platformKeys.me, queryFn: getPlatformPrincipal, retry: false, staleTime: 60_000 });
}

/** Every account, filtered by status on the server. */
export function useAccounts(status: AccountStatus | null) {
  return useQuery({ queryKey: platformKeys.accountList(status), queryFn: () => listAccounts(status) });
}

export function useAccount(id: string | null) {
  return useQuery({ queryKey: platformKeys.account(id ?? ""), queryFn: () => getAccount(id!), enabled: id !== null });
}

export function useCreateAccount() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: CreateAccount) => createAccount(body),
    onSuccess: () => refreshAfterWrite(client, platformKeys.accounts),
  });
}

export function useUpdateAccount(id: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (change: UpdateAccount) => updateAccount(id, change),
    onSuccess: (account) => {
      client.setQueryData(platformKeys.account(id), account);
      return refreshAfterWrite(client, platformKeys.accounts);
    },
  });
}

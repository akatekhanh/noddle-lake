import { keepPreviousData, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  decideSupportAccess,
  getAccountClosure,
  getAccountUsage,
  listAccountSupportAccess,
  listActiveNotices,
  requestAccountClosure,
  withdrawAccountClosure,
  type SupportDecision,
} from "@/lib/api/endpoints/billing";
import type { UsageQuery } from "@/lib/api/endpoints/platform-ops";
import { refreshAfterWrite } from "@/lib/api/query-client";

// Account console hooks of phase 11 (ACCOUNT_ADMIN), and the notices every
// console shows.
export const billingKeys = {
  all: ["billing"] as const,
  usage: (q: UsageQuery) => ["billing", "usage", q] as const,
  support: ["billing", "support"] as const,
  closure: ["billing", "closure"] as const,
  notices: ["notices", "active"] as const,
};

export function useAccountUsage(q: UsageQuery) {
  return useQuery({ queryKey: billingKeys.usage(q), queryFn: () => getAccountUsage(q), placeholderData: keepPreviousData });
}

export function useAccountSupportAccess() {
  return useQuery({ queryKey: billingKeys.support, queryFn: listAccountSupportAccess });
}

export function useDecideSupportAccess() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ id, decision }: { id: string; decision: SupportDecision }) => decideSupportAccess(id, decision),
    onSuccess: () => refreshAfterWrite(client, billingKeys.support),
  });
}

export function useAccountClosure() {
  return useQuery({ queryKey: billingKeys.closure, queryFn: getAccountClosure });
}

export function useRequestClosure() {
  const client = useQueryClient();
  return useMutation({ mutationFn: requestAccountClosure, onSuccess: () => refreshAfterWrite(client, billingKeys.closure) });
}

export function useWithdrawClosure() {
  const client = useQueryClient();
  return useMutation({ mutationFn: withdrawAccountClosure, onSuccess: () => refreshAfterWrite(client, billingKeys.closure) });
}

/** Banners for the caller's account; quiet on failure (a banner is never worth an error). */
export function useActiveNotices() {
  return useQuery({ queryKey: billingKeys.notices, queryFn: listActiveNotices, retry: false, staleTime: 5 * 60_000 });
}

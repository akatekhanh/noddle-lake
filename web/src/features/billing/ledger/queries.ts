import { keepPreviousData, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  createBudget,
  createPaymentMethodSession,
  deleteBudget,
  getAccountBilling,
  getAccountInvoice,
  getAccountRatedUsage,
  listAccountCredits,
  listAccountInvoices,
  listBudgets,
  selectAccountPlan,
  updateBudget,
  type BudgetRequest,
  type RatedQuery,
} from "@/lib/api/endpoints/billing-ledger";
import { refreshAfterWrite } from "@/lib/api/query-client";

// Account console hooks of billing (ADR-034; ACCOUNT_ADMIN).
export const ledgerKeys = {
  all: ["billing", "ledger"] as const,
  overview: ["billing", "ledger", "overview"] as const,
  invoices: ["billing", "ledger", "invoices"] as const,
  invoice: (id: string) => ["billing", "ledger", "invoice", id] as const,
  credits: ["billing", "ledger", "credits"] as const,
  budgets: ["billing", "ledger", "budgets"] as const,
  rated: (q: RatedQuery) => ["billing", "ledger", "rated", q] as const,
};

export function useAccountBilling(options: { enabled?: boolean } = {}) {
  return useQuery({ queryKey: ledgerKeys.overview, queryFn: getAccountBilling, enabled: options.enabled ?? true });
}

export function useAccountInvoices() {
  return useQuery({ queryKey: ledgerKeys.invoices, queryFn: listAccountInvoices });
}

export function useAccountInvoice(id: string | null) {
  return useQuery({ queryKey: ledgerKeys.invoice(id ?? ""), queryFn: () => getAccountInvoice(id!), enabled: id !== null });
}

export function useAccountCredits() {
  return useQuery({ queryKey: ledgerKeys.credits, queryFn: listAccountCredits });
}

export function useBudgets() {
  return useQuery({ queryKey: ledgerKeys.budgets, queryFn: listBudgets });
}

export function useAccountRatedUsage(q: RatedQuery) {
  return useQuery({ queryKey: ledgerKeys.rated(q), queryFn: () => getAccountRatedUsage(q), placeholderData: keepPreviousData });
}

export function useSaveBudget() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ id, body }: { id: string | null; body: BudgetRequest }) => (id ? updateBudget(id, body) : createBudget(body)),
    onSuccess: () => refreshAfterWrite(client, ledgerKeys.budgets),
  });
}

export function useDeleteBudget() {
  const client = useQueryClient();
  return useMutation({ mutationFn: deleteBudget, onSuccess: () => refreshAfterWrite(client, ledgerKeys.budgets) });
}

export function usePaymentMethodSession() {
  const client = useQueryClient();
  return useMutation({ mutationFn: createPaymentMethodSession, onSuccess: () => refreshAfterWrite(client, ledgerKeys.overview) });
}

export function useSelectPlan() {
  const client = useQueryClient();
  return useMutation({ mutationFn: selectAccountPlan, onSuccess: () => refreshAfterWrite(client, ledgerKeys.all) });
}

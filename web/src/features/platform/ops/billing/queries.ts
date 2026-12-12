import { keepPreviousData, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  adjustInvoice,
  createPriceVersion,
  finalizeInvoice,
  getBillingAccount,
  getDunningQueue,
  getInvoice,
  getRatedUsage,
  grantCredit,
  issueCreditNote,
  listBillingAccounts,
  listCredits,
  listInvoices,
  listPriceBooks,
  markInvoicePaid,
  runBillingCycle,
  setAccountPlan,
  setDunningHold,
  type InvoiceStatus,
  type Plan,
  type RatedQuery,
} from "@/lib/api/endpoints/billing-ledger";
import { refreshAfterWrite } from "@/lib/api/query-client";

// Platform console hooks of billing (ADR-034; staff roles, BILLING_ADMIN to change).
export const billingOpsKeys = {
  all: ["platform", "billing"] as const,
  books: ["platform", "billing", "books"] as const,
  accounts: ["platform", "billing", "accounts"] as const,
  account: (id: string) => ["platform", "billing", "account", id] as const,
  credits: (accountId: string | null) => ["platform", "billing", "credits", accountId ?? "all"] as const,
  invoices: (accountId: string | null, status: string | null) => ["platform", "billing", "invoices", accountId ?? "", status ?? ""] as const,
  invoice: (id: string) => ["platform", "billing", "invoice", id] as const,
  dunning: ["platform", "billing", "dunning"] as const,
  rated: (q: RatedQuery) => ["platform", "billing", "rated", q] as const,
};

export const usePriceBooks = () => useQuery({ queryKey: billingOpsKeys.books, queryFn: listPriceBooks });
export const useBillingAccounts = () => useQuery({ queryKey: billingOpsKeys.accounts, queryFn: listBillingAccounts });
export const useBillingAccount = (id: string) => useQuery({ queryKey: billingOpsKeys.account(id), queryFn: () => getBillingAccount(id) });
export const useCredits = (accountId: string | null = null) => useQuery({ queryKey: billingOpsKeys.credits(accountId), queryFn: () => listCredits(accountId) });
export const useInvoices = (accountId: string | null, status: InvoiceStatus | null) =>
  useQuery({ queryKey: billingOpsKeys.invoices(accountId, status), queryFn: () => listInvoices({ account_id: accountId, status }) });
export const useInvoice = (id: string | null) => useQuery({ queryKey: billingOpsKeys.invoice(id ?? ""), queryFn: () => getInvoice(id!), enabled: id !== null });
export const useDunningQueue = () => useQuery({ queryKey: billingOpsKeys.dunning, queryFn: getDunningQueue });
export const useRatedUsage = (q: RatedQuery, enabled = true) =>
  useQuery({ queryKey: billingOpsKeys.rated(q), queryFn: () => getRatedUsage(q), enabled, placeholderData: keepPreviousData });

function useBillingWrite<A, R>(fn: (args: A) => Promise<R>) {
  const client = useQueryClient();
  return useMutation({ mutationFn: fn, onSuccess: () => refreshAfterWrite(client, billingOpsKeys.all) });
}

export const useCreatePriceVersion = () => useBillingWrite(createPriceVersion);
export const useGrantCredit = () => useBillingWrite(grantCredit);
export const useRunBillingCycle = () => useBillingWrite(() => runBillingCycle());
export const useSetAccountPlan = () => useBillingWrite(({ id, plan, book }: { id: string; plan: Plan; book?: string | null }) => setAccountPlan(id, plan, book));
export const useSetDunningHold = () => useBillingWrite(({ id, until, reason }: { id: string; until: number; reason: string }) => setDunningHold(id, until, reason));

export type InvoiceAction =
  | { kind: "finalize" }
  | { kind: "mark-paid" }
  | { kind: "adjust"; amount_micros: number; text: string }
  | { kind: "credit-note"; amount_micros: number; text: string };

export const useInvoiceAction = () =>
  useBillingWrite(({ id, action }: { id: string; action: InvoiceAction }) => {
    switch (action.kind) {
      case "finalize":
        return finalizeInvoice(id);
      case "mark-paid":
        return markInvoicePaid(id);
      case "adjust":
        return adjustInvoice(id, action.amount_micros, action.text);
      default:
        return issueCreditNote(id, action.amount_micros, action.text).then((r) => r.invoice);
    }
  });

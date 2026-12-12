import { ACCOUNT_LEVEL, WORKSPACE_HEADER } from "@/lib/session/dev-token";
import { ApiError } from "../errors";

// Billing (ADR-034): price books, rated usage, plans, invoices, credits,
// budgets and the payment method. These operations are drafted in
// .local/tasks/bill1-openapi-draft.yaml and not yet in contracts/openapi.yaml,
// so the generated `paths` does not know them: the shapes are typed here and
// the calls go through this one fetch helper (same origin /api, like http()).
// Move them to http() once the draft is merged. Money is integer micros of the
// currency unit; times are epoch ms.

export type Plan = "trial" | "pay_as_you_go" | "committed" | "enterprise";
export type BillingMode = "saas" | "hybrid" | "byoc";
export type InvoiceStatus = "draft" | "open" | "past_due" | "paid";
export type SuspendReason = "billing" | "trial_ended";

export type PriceEntry = { meter: string; keys?: Record<string, string>; unit_price_micros: number };
export type MonthlyFee = { code: string; description?: string; amount_micros: number };

export type NewPriceVersion = {
  book: string;
  plan: Plan;
  mode: BillingMode;
  effective_from?: number | null;
  currency?: string | null;
  entries: PriceEntry[];
  monthly_fees?: MonthlyFee[];
  note?: string;
};

export type PriceVersion = Required<Omit<NewPriceVersion, "effective_from" | "currency">> & {
  id: string;
  version: number;
  effective_from: number;
  currency: string;
  created_by: string;
  created_at: number;
};

export type PlanAssignment = { plan: Plan; book: string; effective_from: number; set_by: string; set_at: number };

export type BillingProfile = {
  provider: string | null;
  has_customer: boolean;
  payment_method: string | null;
  payment_method_at: number | null;
  dunning_hold_until: number | null;
  dunning_hold_reason: string | null;
  suspended_for: SuspendReason | null;
  updated_at: number;
};

export type BillingAlert = { id: string; kind: string; severity: "info" | "warning" | "critical"; message: string; created_at: number };

export type BillingAccountRef = { id: string; name: string; mode: BillingMode; status: string; created_at: number };

export type AccountBilling = {
  account: BillingAccountRef;
  plan: PlanAssignment;
  plan_history: PlanAssignment[];
  cycle_start: number;
  cycle_end: number;
  currency: string;
  month_to_date_micros: number;
  credits_remaining_micros: number;
  balance_due_micros: number;
  oldest_overdue_days: number | null;
  profile: BillingProfile;
  trial_ends_at: number | null;
  alerts: BillingAlert[];
  provider: string;
};

export type BillingAccountLine = {
  account: BillingAccountRef;
  plan: PlanAssignment;
  month_to_date_micros: number;
  credits_remaining_micros: number;
  balance_due_micros: number;
  oldest_overdue_days: number | null;
  payment_method: string | null;
  suspended_for: SuspendReason | null;
};

export type Credit = {
  id: string;
  account_id: string;
  kind: "trial" | "commitment" | "promotion" | "credit_note";
  amount_micros: number;
  remaining_micros: number;
  starts_at: number;
  expires_at: number;
  reason: string;
  granted_by: string;
  granted_at: number;
  commitment_id: string | null;
};

export type Invoice = {
  id: string;
  account_id: string;
  number: string;
  period_start: number;
  period_end: number;
  status: InvoiceStatus;
  currency: string;
  subtotal_micros: number;
  credits_micros: number;
  adjustments_micros: number;
  total_micros: number;
  credited_micros: number;
  amount_due_micros: number;
  created_at: number;
  review_ends_at: number;
  finalized_at: number | null;
  due_at: number | null;
  paid_at: number | null;
  provider_url: string | null;
};

export type InvoiceLine = {
  id: string;
  kind: "usage" | "fee" | "commitment_shortfall" | "credit" | "adjustment";
  meter: string | null;
  product: string | null;
  workspace_id: string | null;
  description: string;
  quantity: number;
  unit: string | null;
  amount_micros: number;
};

export type CreditNote = {
  id: string;
  invoice_id: string;
  number: string;
  amount_micros: number;
  reason: string;
  created_by: string;
  created_at: number;
  account_credit_id: string | null;
};

export type InvoiceDetail = Invoice & { lines: InvoiceLine[]; credit_notes: CreditNote[] };

export type DunningEntry = { invoice: Invoice; days_overdue: number; hold_until: number | null; suspended_for: SuspendReason | null };

export type BillingCycle = {
  rated: number;
  drafted: number;
  finalized: number;
  pushed: number;
  reminders: number;
  suspended: number;
  trials_ended: number;
  budget_alerts: number;
  errors: string[];
};

export type RatedGroup = "day" | "account" | "workspace" | "meter" | "product" | "plan";

export type RatedQuery = {
  start_time?: number;
  end_time?: number;
  group_by: RatedGroup[];
  account_id?: string | null;
  workspace_id?: string | null;
  meter?: string | null;
};

export type RatedRow = {
  day: number | null;
  account_id: string | null;
  workspace_id: string | null;
  meter: string | null;
  unit: string | null;
  product: string | null;
  plan: string | null;
  quantity: number;
  amount_micros: number;
  lines: number;
};

export type RatedSummary = { start_time: number; end_time: number; rows: RatedRow[]; total_micros: number };

export type BudgetRequest = {
  name: string;
  scope_kind: "account" | "workspace" | "tag";
  scope_value: string | null;
  amount_micros: number;
  thresholds?: number[] | null;
  hard_cap: boolean;
};

export type Budget = BudgetRequest & { id: string; thresholds: number[]; spent_micros: number; capped: boolean; created_by: string; updated_at: number };

type Query = Record<string, string | number | null | undefined>;

type Init = { method?: "GET" | "POST" | "PUT" | "DELETE"; query?: Query; body?: unknown; account?: boolean };

function url(path: string, query: Query | undefined): string {
  const origin = typeof window === "undefined" ? "http://localhost" : window.location.origin;
  const u = new URL(`${origin}/api${path}`);
  for (const [k, v] of Object.entries(query ?? {})) {
    if (v !== undefined && v !== null && v !== "") u.searchParams.set(k, String(v));
  }
  return u.toString();
}

/** One billing call; throws an ApiError like unwrap(). */
export async function call<T>(path: string, init: Init = {}): Promise<T> {
  const headers: Record<string, string> = {};
  if (init.account) headers[WORKSPACE_HEADER] = ACCOUNT_LEVEL;
  if (init.body !== undefined) headers["Content-Type"] = "application/json";
  const response = await fetch(url(path, init.query), {
    method: init.method ?? "GET",
    headers,
    body: init.body === undefined ? undefined : JSON.stringify(init.body),
  });
  const text = await response.text();
  const data: unknown = text ? JSON.parse(text) : undefined;
  if (!response.ok) throw new ApiError(response.status, data);
  return data as T;
}

const P = "/1.0/platform/billing";
const A = "/1.0/lake/account/billing";
const ACCOUNT = { account: true } as const;

export function ratedParams(q: RatedQuery): Query {
  return {
    start_time: q.start_time,
    end_time: q.end_time,
    group_by: q.group_by.join(","),
    account_id: q.account_id,
    workspace_id: q.workspace_id,
    meter: q.meter,
  };
}

// Platform console (staff roles; BILLING_ADMIN to change anything).

export const listPriceBooks = async () => (await call<{ versions: PriceVersion[] }>(`${P}/price-books`)).versions;
export const createPriceVersion = (body: NewPriceVersion) => call<PriceVersion>(`${P}/price-books`, { method: "POST", body });
export const listBillingAccounts = async () => (await call<{ accounts: BillingAccountLine[] }>(`${P}/accounts`)).accounts;
export const getBillingAccount = (id: string) => call<AccountBilling>(`${P}/accounts/${encodeURIComponent(id)}`);
export const setAccountPlan = (id: string, plan: Plan, book?: string | null) =>
  call<PlanAssignment>(`${P}/accounts/${encodeURIComponent(id)}/plan`, { method: "PUT", body: { plan, book: book || null } });
export const setDunningHold = (id: string, until: number, reason: string) =>
  call<BillingProfile>(`${P}/accounts/${encodeURIComponent(id)}/dunning-hold`, { method: "POST", body: { until, reason } });
export const listCredits = async (accountId?: string | null) =>
  (await call<{ credits: Credit[] }>(`${P}/credits`, { query: { account_id: accountId } })).credits;
export type CreditGrant = { account_id: string; kind: "trial" | "promotion"; amount_micros: number; expires_at: number; reason: string };
export const grantCredit = (body: CreditGrant) => call<Credit>(`${P}/credits`, { method: "POST", body });
export const listInvoices = async (q: { account_id?: string | null; status?: InvoiceStatus | null } = {}) =>
  (await call<{ invoices: Invoice[] }>(`${P}/invoices`, { query: q })).invoices;
export const getInvoice = (id: string) => call<InvoiceDetail>(`${P}/invoices/${encodeURIComponent(id)}`);
export const finalizeInvoice = (id: string) => call<Invoice>(`${P}/invoices/${encodeURIComponent(id)}/finalize`, { method: "POST" });
export const markInvoicePaid = (id: string) => call<Invoice>(`${P}/invoices/${encodeURIComponent(id)}/mark-paid`, { method: "POST" });
export const adjustInvoice = (id: string, amount_micros: number, description: string) =>
  call<Invoice>(`${P}/invoices/${encodeURIComponent(id)}/adjustments`, { method: "POST", body: { amount_micros, description } });
export const issueCreditNote = (id: string, amount_micros: number, reason: string) =>
  call<{ invoice: Invoice; credit_note: CreditNote }>(`${P}/invoices/${encodeURIComponent(id)}/credit-notes`, { method: "POST", body: { amount_micros, reason } });
export const getDunningQueue = async () => (await call<{ entries: DunningEntry[] }>(`${P}/dunning`)).entries;
export const runBillingCycle = () => call<BillingCycle>(`${P}/run`, { method: "POST" });
export const getRatedUsage = (q: RatedQuery) => call<RatedSummary>(`${P}/rated-usage`, { query: ratedParams(q) });

// Account console (ACCOUNT_ADMIN, account-level).

export const getAccountBilling = () => call<AccountBilling>(A, ACCOUNT);
export const listAccountInvoices = async () => (await call<{ invoices: Invoice[] }>(`${A}/invoices`, ACCOUNT)).invoices;
export const getAccountInvoice = (id: string) => call<InvoiceDetail>(`${A}/invoices/${encodeURIComponent(id)}`, ACCOUNT);
export const listAccountCredits = async () => (await call<{ credits: Credit[] }>(`${A}/credits`, ACCOUNT)).credits;
export const listBudgets = async () => (await call<{ budgets: Budget[] }>(`${A}/budgets`, ACCOUNT)).budgets;
export const createBudget = (body: BudgetRequest) => call<Budget>(`${A}/budgets`, { method: "POST", body, ...ACCOUNT });
export const updateBudget = (id: string, body: BudgetRequest) =>
  call<Budget>(`${A}/budgets/${encodeURIComponent(id)}`, { method: "PUT", body, ...ACCOUNT });
export const deleteBudget = (id: string) => call<void>(`${A}/budgets/${encodeURIComponent(id)}`, { method: "DELETE", ...ACCOUNT });
export const createPaymentMethodSession = () =>
  call<{ url: string; attached: string | null }>(`${A}/payment-method`, { method: "POST", ...ACCOUNT });
export const getAccountRatedUsage = (q: RatedQuery) =>
  call<RatedSummary>(`${A}/rated-usage`, { query: ratedParams({ ...q, account_id: null }), ...ACCOUNT });
export const selectAccountPlan = (plan: "pay_as_you_go") => call<PlanAssignment>(`${A}/plan`, { method: "POST", body: { plan }, ...ACCOUNT });

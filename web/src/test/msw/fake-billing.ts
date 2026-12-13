import { http, HttpResponse } from "msw";
import type { AccountBilling, Budget, Credit, Invoice, InvoiceDetail, PriceVersion, SuspendReason } from "@/lib/api/endpoints/billing-ledger";

// Billing (ADR-034): a small in-memory ledger for the platform and account
// consoles. Placeholder numbers only. resetFakeBilling() runs before each test.
// `suspendedFor` makes the account suspended by billing (business-spec
// tenancy rules): picking a plan or a payment lifts it.
const API = "*/api/1.0";
const MONTH = Date.UTC(2026, 10, 1);
const ACCOUNT_ID = "00000000-0000-0000-0000-0000000000a1";

type State = {
  versions: PriceVersion[];
  invoices: InvoiceDetail[];
  credits: Credit[];
  budgets: Budget[];
  paymentMethod: string | null;
  plan: AccountBilling["plan"];
  suspendedFor: SuspendReason | null;
};

let state: State = fresh();

function fresh(): State {
  return {
    versions: [
      {
        id: "pv-1",
        book: "standard",
        plan: "pay_as_you_go",
        mode: "saas",
        version: 1,
        effective_from: Date.UTC(2026, 0, 1),
        currency: "usd",
        entries: [{ meter: "compute.nu_hours", keys: {}, unit_price_micros: 100_000 }],
        monthly_fees: [],
        note: "Development placeholder prices",
        created_by: "system",
        created_at: Date.UTC(2026, 0, 1),
      },
    ],
    invoices: [invoice("inv-1", "DEV-2026-10-0001", "open", 12_340_000)],
    credits: [],
    budgets: [],
    paymentMethod: null,
    suspendedFor: null,
    plan: { plan: "trial", book: "standard", effective_from: Date.UTC(2026, 9, 1), set_by: "system", set_at: Date.UTC(2026, 9, 1) },
  };
}

function invoice(id: string, number: string, status: Invoice["status"], total: number): InvoiceDetail {
  return {
    id,
    account_id: ACCOUNT_ID,
    number,
    period_start: Date.UTC(2026, 9, 1),
    period_end: MONTH,
    status,
    currency: "usd",
    subtotal_micros: total,
    credits_micros: 0,
    adjustments_micros: 0,
    total_micros: total,
    credited_micros: 0,
    amount_due_micros: status === "paid" ? 0 : total,
    created_at: MONTH,
    review_ends_at: MONTH + 3 * 86_400_000,
    finalized_at: status === "draft" ? null : MONTH + 3 * 86_400_000,
    due_at: status === "draft" ? null : MONTH + 33 * 86_400_000,
    paid_at: status === "paid" ? MONTH + 5 * 86_400_000 : null,
    provider_url: null,
    lines: [
      { id: `${id}-l1`, kind: "usage", meter: "compute.nu_hours", product: "jobs", workspace_id: null, description: "Compute", quantity: total / 100_000, unit: "nu_hour", amount_micros: total },
    ],
    credit_notes: [],
  };
}

export function resetFakeBilling() {
  state = fresh();
}

export function seedFakeBilling(change: (s: State) => void) {
  change(state);
}

function overview(): AccountBilling {
  const due = state.invoices.reduce((sum, i) => sum + (i.status === "open" || i.status === "past_due" ? i.amount_due_micros : 0), 0);
  return {
    account: { id: ACCOUNT_ID, name: "Acme", mode: "saas", status: state.suspendedFor ? "suspended" : "active", created_at: Date.UTC(2026, 9, 1) },
    plan: state.plan,
    plan_history: [state.plan],
    cycle_start: MONTH,
    cycle_end: Date.UTC(2026, 11, 1),
    currency: "usd",
    month_to_date_micros: 4_500_000,
    credits_remaining_micros: state.credits.reduce((s, c) => s + c.remaining_micros, 0),
    balance_due_micros: due,
    oldest_overdue_days: null,
    profile: {
      provider: "fake",
      has_customer: true,
      payment_method: state.paymentMethod,
      payment_method_at: state.paymentMethod ? MONTH : null,
      dunning_hold_until: null,
      dunning_hold_reason: null,
      suspended_for: state.suspendedFor,
      updated_at: MONTH,
    },
    trial_ends_at: state.plan.plan === "trial" ? Date.UTC(2026, 10, 15) : null,
    alerts: [],
    provider: "fake",
  };
}

function listed(i: InvoiceDetail): Invoice {
  const copy: Partial<InvoiceDetail> = { ...i };
  delete copy.lines;
  delete copy.credit_notes;
  return copy as Invoice;
}

function find(id: string | readonly string[] | undefined) {
  return state.invoices.find((i) => i.id === id);
}

export const fakeBillingHandlers = [
  // Platform console.
  http.get(`${API}/platform/billing/price-books`, () => HttpResponse.json({ versions: state.versions })),
  http.post(`${API}/platform/billing/price-books`, async ({ request }) => {
    const body = (await request.json()) as PriceVersion;
    const version = { ...body, id: `pv-${state.versions.length + 1}`, version: state.versions.length + 1, created_by: "root", created_at: Date.now() };
    state.versions.push(version as PriceVersion);
    return HttpResponse.json(version, { status: 201 });
  }),
  http.get(`${API}/platform/billing/accounts`, () => {
    const o = overview();
    return HttpResponse.json({
      accounts: [
        {
          account: o.account,
          plan: o.plan,
          month_to_date_micros: o.month_to_date_micros,
          credits_remaining_micros: o.credits_remaining_micros,
          balance_due_micros: o.balance_due_micros,
          oldest_overdue_days: null,
          payment_method: o.profile.payment_method,
          suspended_for: null,
        },
      ],
    });
  }),
  http.get(`${API}/platform/billing/accounts/:id`, () => HttpResponse.json(overview())),
  http.get(`${API}/platform/billing/credits`, () => HttpResponse.json({ credits: state.credits })),
  http.post(`${API}/platform/billing/credits`, async ({ request }) => {
    const body = (await request.json()) as Credit;
    const credit: Credit = { ...body, id: `cr-${state.credits.length + 1}`, remaining_micros: body.amount_micros, starts_at: Date.now(), granted_by: "root", granted_at: Date.now(), commitment_id: null };
    state.credits.push(credit);
    return HttpResponse.json(credit, { status: 201 });
  }),
  http.get(`${API}/platform/billing/invoices`, () => HttpResponse.json({ invoices: state.invoices.map(listed) })),
  http.get(`${API}/platform/billing/invoices/:id`, ({ params }) => {
    const i = find(params.id);
    return i ? HttpResponse.json(i) : HttpResponse.json({ error_code: "NOT_FOUND", message: "no such invoice" }, { status: 404 });
  }),
  http.post(`${API}/platform/billing/invoices/:id/mark-paid`, ({ params }) => {
    const i = find(params.id);
    if (!i) return HttpResponse.json({ error_code: "NOT_FOUND", message: "no such invoice" }, { status: 404 });
    Object.assign(i, { status: "paid", amount_due_micros: 0, paid_at: Date.now() });
    return HttpResponse.json(listed(i));
  }),
  http.post(`${API}/platform/billing/invoices/:id/credit-notes`, async ({ params, request }) => {
    const i = find(params.id);
    if (!i) return HttpResponse.json({ error_code: "NOT_FOUND", message: "no such invoice" }, { status: 404 });
    const body = (await request.json()) as { amount_micros: number; reason: string };
    const note = { id: `cn-${i.credit_notes.length + 1}`, invoice_id: i.id, number: `${i.number}-CN${i.credit_notes.length + 1}`, amount_micros: body.amount_micros, reason: body.reason, created_by: "root", created_at: Date.now(), account_credit_id: null };
    i.credit_notes.push(note);
    i.credited_micros += body.amount_micros;
    i.amount_due_micros = Math.max(0, i.amount_due_micros - body.amount_micros);
    return HttpResponse.json({ invoice: listed(i), credit_note: note }, { status: 201 });
  }),
  http.get(`${API}/platform/billing/dunning`, () => HttpResponse.json({ entries: [] })),
  http.post(`${API}/platform/billing/run`, () =>
    HttpResponse.json({ rated: 3, drafted: 1, finalized: 0, pushed: 0, reminders: 0, suspended: 0, trials_ended: 0, budget_alerts: 0, errors: [] }),
  ),
  http.get(`${API}/platform/billing/rated-usage`, () => HttpResponse.json({ start_time: 0, end_time: 0, rows: [], total_micros: 0 })),
  // Account console.
  http.get(`${API}/lake/account/billing`, () => HttpResponse.json(overview())),
  http.get(`${API}/lake/account/billing/invoices`, () => HttpResponse.json({ invoices: state.invoices.filter((i) => i.status !== "draft").map(listed) })),
  http.get(`${API}/lake/account/billing/invoices/:id`, ({ params }) => {
    const i = find(params.id);
    return i && i.status !== "draft" ? HttpResponse.json(i) : HttpResponse.json({ error_code: "NOT_FOUND", message: "no such invoice" }, { status: 404 });
  }),
  http.get(`${API}/lake/account/billing/credits`, () => HttpResponse.json({ credits: state.credits })),
  http.get(`${API}/lake/account/billing/budgets`, () => HttpResponse.json({ budgets: state.budgets })),
  http.post(`${API}/lake/account/billing/budgets`, async ({ request }) => {
    const body = (await request.json()) as Budget;
    const budget: Budget = { ...body, id: `b-${state.budgets.length + 1}`, thresholds: body.thresholds ?? [50, 80, 100], spent_micros: 0, capped: false, created_by: "admin", updated_at: Date.now() };
    state.budgets.push(budget);
    return HttpResponse.json(budget, { status: 201 });
  }),
  http.delete(`${API}/lake/account/billing/budgets/:id`, ({ params }) => {
    state.budgets = state.budgets.filter((b) => b.id !== params.id);
    return new HttpResponse(null, { status: 204 });
  }),
  http.post(`${API}/lake/account/billing/payment-method`, () => {
    state.paymentMethod = "fake card ending 4242";
    return HttpResponse.json({ url: "http://localhost/account/billing", attached: state.paymentMethod });
  }),
  http.get(`${API}/lake/account/billing/rated-usage`, () => HttpResponse.json({ start_time: 0, end_time: 0, rows: [], total_micros: 0 })),
  http.post(`${API}/lake/account/billing/plan`, () => {
    state.plan = { plan: "pay_as_you_go", book: "standard", effective_from: Date.now(), set_by: "admin", set_at: Date.now() };
    if (state.suspendedFor === "trial_ended") state.suspendedFor = null;
    return HttpResponse.json(state.plan);
  }),
];

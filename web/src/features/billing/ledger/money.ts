// Money on the wire is integer micros of the currency unit (1 = 0.000001);
// the consoles show it in the currency, to the cent (prices to the micro).

export const MICROS = 1_000_000;

/** 12_340_000 micros of usd -> "$12.34" (or "12.34 EUR" style for others). */
export function formatMoney(micros: number, currency = "usd", precise = false): string {
  const value = micros / MICROS;
  const digits = precise ? 6 : 2;
  try {
    return new Intl.NumberFormat("en-US", {
      style: "currency",
      currency: currency.toUpperCase(),
      minimumFractionDigits: 2,
      maximumFractionDigits: digits,
    }).format(value);
  } catch {
    return `${value.toFixed(2)} ${currency.toUpperCase()}`;
  }
}

/** "12.34" typed in a form -> micros (whole cents); null when it is not a number. */
export function parseMoney(raw: string): number | null {
  const text = raw.trim();
  if (!/^-?\d+(\.\d{1,2})?$/.test(text)) return null;
  return Math.round(Number(text) * 100) * 10_000;
}

/** A unit price typed in a form ("0.105") -> micros; up to 6 decimals. */
export function parsePrice(raw: string): number | null {
  const text = raw.trim();
  if (!/^\d+(\.\d{1,6})?$/.test(text)) return null;
  return Math.round(Number(text) * MICROS);
}

export const PLAN_LABEL: Record<string, string> = {
  trial: "Trial",
  pay_as_you_go: "Pay as you go",
  committed: "Committed",
  enterprise: "Enterprise",
};

export const INVOICE_STATUS_LABEL: Record<string, string> = {
  draft: "Draft (in review)",
  open: "Open",
  past_due: "Past due",
  paid: "Paid",
};

/** The canonical status pill an invoice status maps to (monochrome; past due is the only error). */
export const INVOICE_STATUS_PILL: Record<string, string> = {
  draft: "pending",
  open: "ready",
  past_due: "failed",
  paid: "succeeded",
};

export const CREDIT_KIND_LABEL: Record<string, string> = {
  trial: "Trial",
  commitment: "Commitment",
  promotion: "Promotion",
  credit_note: "Credit note",
};

/** "2026-11" for a cycle that starts at `ms`. */
export function cycleLabel(ms: number): string {
  return new Date(ms).toISOString().slice(0, 7);
}

/** YYYY-MM-DD (UTC). */
export function dayLabel(ms: number | null | undefined): string {
  return ms == null ? "-" : new Date(ms).toISOString().slice(0, 10);
}

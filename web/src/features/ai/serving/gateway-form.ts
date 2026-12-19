import type { Guardrails, PiiMode, ServingEndpointConfig } from "@/lib/api/endpoints/ai";
import type { components } from "@/lib/api/schema";

// AI gateway settings of one endpoint as plain data (business-spec
// ai.ai_gateway): rate limits (calls and/or tokens a minute, per endpoint,
// per caller, or for a named user, group or service principal), usage
// tracking, payload logging, and guardrails - blocked keywords and PII
// handling on input and output. Validation mirrors the server's: one limit
// per (key, principal), calls or tokens above 0, a principal exactly when
// the key names one.

export type ServingRateLimit = components["schemas"]["ServingRateLimit"];
export type LimitKey = ServingRateLimit["key"];

export type LimitRow = {
  /** Local key of the row. */
  id: string;
  key: LimitKey;
  /** The user, group or service principal (user / group / service_principal keys). */
  principal: string;
  calls: string;
  tokens: string;
};

export type GatewayDraft = {
  limits: LimitRow[];
  usageTracking: boolean;
  payloadLogging: boolean;
  /** One keyword or phrase per line. */
  keywords: string;
  pii: PiiMode;
};

export const LIMIT_KEYS: LimitKey[] = ["endpoint", "principal", "user", "group", "service_principal"];

export const LIMIT_LABEL: Record<LimitKey, string> = {
  endpoint: "Endpoint",
  principal: "Per caller",
  user: "User",
  group: "Group",
  service_principal: "Service principal",
};

export const LIMIT_HINT: Record<LimitKey, string> = {
  endpoint: "One bucket shared by every caller.",
  principal: "Each caller gets its own bucket.",
  user: "This user's own bucket, in place of the per-caller one.",
  group: "One bucket shared by the group's members.",
  service_principal: "This service principal's own bucket, in place of the per-caller one.",
};

/** Whether a limit of this key names a principal. */
export function needsPrincipal(key: LimitKey): boolean {
  return key === "user" || key === "group" || key === "service_principal";
}

let nextRow = 0;

export function newLimitRow(patch: Partial<Omit<LimitRow, "id">> = {}): LimitRow {
  nextRow += 1;
  return { id: `l${nextRow}`, key: "principal", principal: "", calls: "", tokens: "", ...patch };
}

function text(value: number | undefined | null): string {
  return value === undefined || value === null ? "" : String(value);
}

export function gatewayDraft(config: ServingEndpointConfig): GatewayDraft {
  return {
    limits: (config.rate_limits ?? []).map((limit) =>
      newLimitRow({ key: limit.key, principal: limit.principal ?? "", calls: text(limit.calls), tokens: text(limit.tokens) }),
    ),
    usageTracking: config.usage_tracking ?? true,
    payloadLogging: config.payload_logging ?? false,
    keywords: (config.guardrails?.blocked_keywords ?? []).join("\n"),
    pii: config.guardrails?.pii ?? "none",
  };
}

export function parseKeywords(raw: string): string[] {
  const seen = new Set<string>();
  return raw
    .split("\n")
    .map((k) => k.trim())
    .filter((k) => k !== "" && !seen.has(k.toLowerCase()) && Boolean(seen.add(k.toLowerCase())));
}

export type LimitErrors = Partial<Record<"principal" | "calls" | "tokens" | "row", string>>;
/** Errors by row id; a row without errors is absent. */
export type GatewayErrors = Record<string, LimitErrors>;

const WHOLE = /^\d+$/;

function rate(value: string): "empty" | "ok" | "bad" {
  const v = value.trim();
  if (v === "") return "empty";
  return WHOLE.test(v) && Number(v) >= 1 ? "ok" : "bad";
}

/** Identity of a limit for the one-per-(key, principal) rule. */
function limitIdentity(row: LimitRow): string {
  return `${row.key}\u0000${needsPrincipal(row.key) ? row.principal.trim() : ""}`;
}

function article(word: string): string {
  return /^[aeiou]/i.test(word) ? "an" : "a";
}

export function validateGateway(draft: GatewayDraft): GatewayErrors {
  const errors: GatewayErrors = {};
  const seen = new Set<string>();
  for (const row of draft.limits) {
    const e: LimitErrors = {};
    const calls = rate(row.calls);
    const tokens = rate(row.tokens);
    if (calls === "bad") e.calls = "A whole number above 0.";
    if (tokens === "bad") e.tokens = "A whole number above 0.";
    if (calls === "empty" && tokens === "empty") e.row = "Set calls or tokens a minute, or remove the limit.";
    if (needsPrincipal(row.key) && row.principal.trim() === "") e.principal = `Name the ${LIMIT_LABEL[row.key].toLowerCase()}.`;
    const identity = limitIdentity(row);
    if (!e.principal && seen.has(identity)) {
      e.row = needsPrincipal(row.key)
        ? `${row.principal.trim()} already has a ${LIMIT_LABEL[row.key].toLowerCase()} limit.`
        : `There is already ${article(LIMIT_LABEL[row.key])} ${LIMIT_LABEL[row.key].toLowerCase()} limit.`;
    }
    seen.add(identity);
    if (Object.keys(e).length > 0) errors[row.id] = e;
  }
  return errors;
}

export function hasGatewayErrors(errors: GatewayErrors): boolean {
  return Object.keys(errors).length > 0;
}

export function toRateLimits(rows: LimitRow[]): ServingRateLimit[] {
  return rows.map((row) => ({
    key: row.key,
    ...(needsPrincipal(row.key) ? { principal: row.principal.trim() } : {}),
    ...(row.calls.trim() ? { calls: Number(row.calls) } : {}),
    ...(row.tokens.trim() ? { tokens: Number(row.tokens) } : {}),
    renewal_period: "minute" as const,
  }));
}

/** The config with these gateway settings; served entities, traffic, fallback and the inference table stay. */
export function withGateway(config: ServingEndpointConfig, draft: GatewayDraft): ServingEndpointConfig {
  const keywords = parseKeywords(draft.keywords);
  const guardrails: Guardrails | null = keywords.length > 0 || draft.pii !== "none" ? { blocked_keywords: keywords, pii: draft.pii } : null;
  return { ...config, rate_limits: toRateLimits(draft.limits), usage_tracking: draft.usageTracking, payload_logging: draft.payloadLogging, guardrails };
}

/** "per endpoint", "per caller", "for user ann@example.com", "for group analysts". */
export function limitScope(limit: Pick<ServingRateLimit, "key" | "principal">): string {
  switch (limit.key) {
    case "endpoint":
      return "per endpoint";
    case "principal":
      return "per caller";
    case "user":
      return `for user ${limit.principal ?? "?"}`;
    case "group":
      return `for group ${limit.principal ?? "?"}`;
    case "service_principal":
      return `for service principal ${limit.principal ?? "?"}`;
  }
}

/** One line per setting for summaries: "100 calls a minute per caller", "PII masked", ... */
export function gatewaySummary(config: ServingEndpointConfig): string[] {
  const lines: string[] = [];
  for (const limit of config.rate_limits ?? []) {
    const parts = [limit.calls ? `${limit.calls} calls` : null, limit.tokens ? `${limit.tokens} tokens` : null].filter(Boolean);
    if (parts.length > 0) lines.push(`${parts.join(", ")} a minute ${limitScope(limit)}`);
  }
  const fallback = config.fallback?.length ?? 0;
  if (fallback > 0) lines.push(`fallback to ${fallback} entit${fallback === 1 ? "y" : "ies"}`);
  const keywords = config.guardrails?.blocked_keywords?.length ?? 0;
  if (keywords > 0) lines.push(`${keywords} blocked keyword${keywords === 1 ? "" : "s"}`);
  if (config.guardrails?.pii === "block") lines.push("PII blocked");
  if (config.guardrails?.pii === "mask") lines.push("PII masked");
  return lines;
}

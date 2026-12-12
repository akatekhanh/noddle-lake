import type { Guardrails, PiiMode, RateLimit, ServingEndpointConfig } from "@/lib/api/endpoints/ai";

// AI gateway settings of one endpoint as plain data (business-spec
// ai.ai_gateway): rate limits per endpoint and per principal (calls or
// tokens per minute; empty = no limit), usage tracking, payload logging,
// and guardrails - blocked keywords and PII handling on input and output.

export type LimitKey = RateLimit["key"] & string;

export type GatewayDraft = {
  limits: Record<LimitKey, { calls: string; tokens: string }>;
  usageTracking: boolean;
  payloadLogging: boolean;
  /** One keyword or phrase per line. */
  keywords: string;
  pii: PiiMode;
};

export const LIMIT_KEYS: LimitKey[] = ["endpoint", "principal"];

export const LIMIT_LABEL: Record<LimitKey, string> = { endpoint: "Whole endpoint", principal: "Each caller" };

function text(value: number | undefined): string {
  return value === undefined || value === null ? "" : String(value);
}

export function gatewayDraft(config: ServingEndpointConfig): GatewayDraft {
  const limit = (key: LimitKey) => config.rate_limits?.find((r) => r.key === key);
  return {
    limits: {
      endpoint: { calls: text(limit("endpoint")?.calls), tokens: text(limit("endpoint")?.tokens) },
      principal: { calls: text(limit("principal")?.calls), tokens: text(limit("principal")?.tokens) },
    },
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

export type GatewayErrors = Partial<Record<`${LimitKey}.${"calls" | "tokens"}`, string>>;

const WHOLE = /^\d+$/;

export function validateGateway(draft: GatewayDraft): GatewayErrors {
  const errors: GatewayErrors = {};
  for (const key of LIMIT_KEYS) {
    for (const field of ["calls", "tokens"] as const) {
      const value = draft.limits[key][field].trim();
      if (value !== "" && (!WHOLE.test(value) || Number(value) < 1)) errors[`${key}.${field}`] = "A whole number above 0, or empty for no limit.";
    }
  }
  return errors;
}

/** The config with these gateway settings; served entities and traffic stay. */
export function withGateway(config: ServingEndpointConfig, draft: GatewayDraft): ServingEndpointConfig {
  const rateLimits: RateLimit[] = LIMIT_KEYS.flatMap((key) => {
    const { calls, tokens } = draft.limits[key];
    if (calls.trim() === "" && tokens.trim() === "") return [];
    return [
      {
        key,
        renewal_period: "minute" as const,
        ...(calls.trim() ? { calls: Number(calls) } : {}),
        ...(tokens.trim() ? { tokens: Number(tokens) } : {}),
      },
    ];
  });
  const keywords = parseKeywords(draft.keywords);
  const guardrails: Guardrails | null = keywords.length > 0 || draft.pii !== "none" ? { blocked_keywords: keywords, pii: draft.pii } : null;
  return { ...config, rate_limits: rateLimits, usage_tracking: draft.usageTracking, payload_logging: draft.payloadLogging, guardrails };
}

/** One line per setting for summaries: "100 calls/min per caller", "PII masked", ... */
export function gatewaySummary(config: ServingEndpointConfig): string[] {
  const lines: string[] = [];
  for (const limit of config.rate_limits ?? []) {
    const who = limit.key === "principal" ? "per caller" : "per endpoint";
    const parts = [limit.calls ? `${limit.calls} calls` : null, limit.tokens ? `${limit.tokens} tokens` : null].filter(Boolean);
    if (parts.length > 0) lines.push(`${parts.join(", ")} a minute ${who}`);
  }
  const keywords = config.guardrails?.blocked_keywords?.length ?? 0;
  if (keywords > 0) lines.push(`${keywords} blocked keyword${keywords === 1 ? "" : "s"}`);
  if (config.guardrails?.pii === "block") lines.push("PII blocked");
  if (config.guardrails?.pii === "mask") lines.push("PII masked");
  return lines;
}

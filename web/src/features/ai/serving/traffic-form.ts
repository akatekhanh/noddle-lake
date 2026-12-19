import type { ServingEndpointConfig } from "@/lib/api/endpoints/ai";

// Traffic split and fallback of one endpoint as plain data. The split gives
// each served entity a whole percentage summing to 100; the fallback is an
// ordered list of served entity names tried when the picked entity answers
// 429 or 5xx or cannot be reached (max 10, served entities only, no
// duplicates - the server's rules).

export const MAX_FALLBACK = 10;

export type TrafficDraft = {
  /** Share in percent as typed, by served entity name. */
  shares: Record<string, string>;
  fallback: string[];
};

export type TrafficErrors = {
  shares: Record<string, string>;
  total?: string;
  fallback?: string;
};

const WHOLE = /^\d+$/;

function entityNames(config: ServingEndpointConfig): string[] {
  return config.served_entities.map((e) => e.name);
}

export function trafficDraft(config: ServingEndpointConfig): TrafficDraft {
  const names = entityNames(config);
  const routes = config.traffic ?? [];
  const single = names.length === 1 && routes.length === 0;
  const shares: Record<string, string> = {};
  for (const name of names) shares[name] = String(single ? 100 : (routes.find((r) => r.served_entity === name)?.percentage ?? 0));
  return { shares, fallback: [...(config.fallback ?? [])] };
}

/** A share as a number; anything but a whole number counts as 0. */
export function shareOf(draft: TrafficDraft, name: string): number {
  const raw = (draft.shares[name] ?? "").trim();
  return WHOLE.test(raw) ? Number(raw) : 0;
}

export function shareTotal(draft: TrafficDraft, names: string[]): number {
  return names.reduce((sum, name) => sum + shareOf(draft, name), 0);
}

/** 100 split evenly over `names`, the remainder on the first. */
export function evenShares(names: string[]): Record<string, string> {
  const share = names.length > 0 ? Math.floor(100 / names.length) : 0;
  return Object.fromEntries(names.map((name, i) => [name, String(i === 0 ? 100 - share * (names.length - 1) : share)]));
}

export function validateTraffic(draft: TrafficDraft, names: string[]): TrafficErrors {
  const errors: TrafficErrors = { shares: {} };
  for (const name of names) {
    const raw = (draft.shares[name] ?? "").trim();
    if (!WHOLE.test(raw) || Number(raw) > 100) errors.shares[name] = "A whole number from 0 to 100.";
  }
  const total = shareTotal(draft, names);
  if (names.length > 0 && total !== 100) errors.total = `Traffic adds up to ${total}%; it must be exactly 100%.`;
  const known = new Set(names);
  const seen = new Set<string>();
  for (const name of draft.fallback) {
    if (!known.has(name)) errors.fallback = `${name} is not a served entity of this endpoint.`;
    else if (seen.has(name)) errors.fallback = `${name} is in the fallback list twice.`;
    seen.add(name);
  }
  if (draft.fallback.length > MAX_FALLBACK) errors.fallback = `At most ${MAX_FALLBACK} fallback entities.`;
  return errors;
}

export function hasTrafficErrors(errors: TrafficErrors): boolean {
  return Boolean(errors.total || errors.fallback || Object.keys(errors.shares).length > 0);
}

/** Served entities that can still be added to the fallback list, in config order. */
export function fallbackCandidates(names: string[], fallback: string[]): string[] {
  return names.filter((name) => !fallback.includes(name));
}

/** `list` with the item at `index` moved by `delta` places (clamped); the same list when it cannot move. */
export function moveItem<T>(list: T[], index: number, delta: number): T[] {
  const target = index + delta;
  if (index < 0 || index >= list.length || target < 0 || target >= list.length) return list;
  const next = [...list];
  const [item] = next.splice(index, 1);
  next.splice(target, 0, item as T);
  return next;
}

/** The config with this split and fallback; everything else stays. */
export function withTraffic(config: ServingEndpointConfig, draft: TrafficDraft): ServingEndpointConfig {
  const names = entityNames(config);
  return {
    ...config,
    traffic: names.map((name) => ({ served_entity: name, percentage: shareOf(draft, name) })),
    fallback: draft.fallback.filter((name) => names.includes(name)),
  };
}

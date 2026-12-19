"use client";

import { useCallback, useContext, useEffect, useSyncExternalStore, createContext } from "react";

// Recently opened pages and objects of one console, newest first, kept in
// localStorage per scope (the console frame scopes them by console, account,
// principal and workspace). The command palette lists them. Pages record an
// object with a good label through useRecordRecent; the frame records every
// deeper-than-area path with a label built from the nav.

export type RecentItem = {
  href: string;
  label: string;
  /** What it is, shown muted ("Table", "Job run"). */
  kind?: string;
  /** Nav item id of the area (gives the palette its icon). */
  area?: string;
  at: number;
};

const MAX = 8;
const EVENT = "lake:recent";
const EMPTY: RecentItem[] = [];
const cache = new Map<string, { raw: string | null; items: RecentItem[] }>();

function storageKey(scope: string): string {
  return `lake.recent.${scope}`;
}

export function readRecent(scope: string): RecentItem[] {
  let raw: string | null = null;
  try {
    raw = window.localStorage.getItem(storageKey(scope));
  } catch {
    return EMPTY;
  }
  const hit = cache.get(scope);
  if (hit && hit.raw === raw) return hit.items;
  let items: RecentItem[] = EMPTY;
  try {
    const parsed: unknown = raw ? JSON.parse(raw) : [];
    if (Array.isArray(parsed)) items = parsed.filter((i): i is RecentItem => typeof i?.href === "string" && typeof i?.label === "string").slice(0, MAX);
  } catch {
    items = EMPTY;
  }
  cache.set(scope, { raw, items });
  return items;
}

/** Puts `item` first (replacing an entry with the same href); a page's explicit label wins over the frame's derived one. */
export function recordRecent(scope: string, item: Omit<RecentItem, "at">, options: { weak?: boolean } = {}): void {
  const current = readRecent(scope);
  const existing = current.find((i) => i.href === item.href);
  const merged: RecentItem = options.weak && existing ? { ...existing, at: Date.now() } : { ...existing, ...item, at: Date.now() };
  const next = [merged, ...current.filter((i) => i.href !== item.href)].slice(0, MAX);
  try {
    window.localStorage.setItem(storageKey(scope), JSON.stringify(next));
  } catch {
    return;
  }
  window.dispatchEvent(new Event(EVENT));
}

export function clearRecent(scope: string): void {
  try {
    window.localStorage.removeItem(storageKey(scope));
  } catch {
    return;
  }
  window.dispatchEvent(new Event(EVENT));
}

function subscribe(onChange: () => void) {
  window.addEventListener(EVENT, onChange);
  window.addEventListener("storage", onChange);
  return () => {
    window.removeEventListener(EVENT, onChange);
    window.removeEventListener("storage", onChange);
  };
}

export function useRecentItems(scope: string): RecentItem[] {
  return useSyncExternalStore(
    subscribe,
    () => readRecent(scope),
    () => EMPTY,
  );
}

/** The recent-items scope of the console the component renders in (null outside a console frame). */
export const RecentScopeContext = createContext<string | null>(null);

/**
 * Records the current object (a table, a job, a run) as recently opened,
 * once its label is known. No-op outside a console frame.
 *
 *   useRecordRecent(table ? { href: pathname, label: table.full_name, kind: "Table" } : null);
 */
export function useRecordRecent(item: Omit<RecentItem, "at"> | null): void {
  const scope = useContext(RecentScopeContext);
  const record = useCallback((next: Omit<RecentItem, "at">) => scope && recordRecent(scope, next), [scope]);
  const href = item?.href;
  const label = item?.label;
  const kind = item?.kind;
  const area = item?.area;
  useEffect(() => {
    if (href && label) record({ href, label, kind, area });
  }, [href, label, kind, area, record]);
}

/** Recent items of the console the component renders in (empty outside a console frame). */
export function useConsoleRecent(): RecentItem[] {
  const scope = useContext(RecentScopeContext);
  const items = useRecentItems(scope ?? "");
  return scope ? items : EMPTY;
}

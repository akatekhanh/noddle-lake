"use client";

import { useCallback, useMemo, useSyncExternalStore } from "react";

// Query tabs of the SQL editor, kept in localStorage per workspace. Only the
// statement text and its context are stored - never results, statement ids
// or tokens (results are data-plane content and live in memory only). When
// storage is blocked the tabs still work for the life of the page.

/** Target of a tab: a warehouse id, or the serving engine's marts. */
export const MARTS_TARGET = "marts";

export type QueryTab = {
  id: string;
  title: string;
  sql: string;
  /** Warehouse id, MARTS_TARGET, or null for "pick the default". */
  target: string | null;
  catalog: string;
  schema: string;
};

type Stored = { tabs: QueryTab[]; active: string };

const EVENT = "lake:sql-tabs";
const memory = new Map<string, string>();

function storageKey(workspaceId: string): string {
  return `lake:sql-tabs:${workspaceId}`;
}

function newTab(id: string, n: number): QueryTab {
  return { id, title: `Query ${n}`, sql: "", target: null, catalog: "", schema: "" };
}

const DEFAULT: Stored = { tabs: [newTab("q1", 1)], active: "q1" };

function read(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    // Blocked storage: the in-memory copy keeps the page working.
    return memory.get(key) ?? null;
  }
}

function write(key: string, value: string): void {
  try {
    window.localStorage.setItem(key, value);
  } catch {
    memory.set(key, value);
  }
  window.dispatchEvent(new Event(EVENT));
}

function isTab(value: unknown): value is QueryTab {
  const tab = value as Partial<QueryTab> | null;
  return (
    typeof tab?.id === "string" &&
    typeof tab.title === "string" &&
    typeof tab.sql === "string" &&
    (tab.target === null || typeof tab.target === "string") &&
    typeof tab.catalog === "string" &&
    typeof tab.schema === "string"
  );
}

export function parseTabs(raw: string | null): Stored {
  if (!raw) return DEFAULT;
  try {
    const value = JSON.parse(raw) as Partial<Stored>;
    const tabs = Array.isArray(value.tabs) ? value.tabs.filter(isTab) : [];
    if (tabs.length === 0) return DEFAULT;
    const active = tabs.some((t) => t.id === value.active) ? (value.active as string) : tabs[0]!.id;
    return { tabs, active };
  } catch {
    return DEFAULT;
  }
}

function nextNumber(tabs: QueryTab[]): number {
  const used = tabs.map((t) => Number(/^Query (\d+)$/.exec(t.title)?.[1] ?? 0));
  return Math.max(0, ...used) + 1;
}

/** The workspace's query tabs and the operations on them. */
export function useQueryTabs(workspaceId: string) {
  const key = storageKey(workspaceId);
  const subscribe = useCallback((onChange: () => void) => {
    window.addEventListener(EVENT, onChange);
    window.addEventListener("storage", onChange);
    return () => {
      window.removeEventListener(EVENT, onChange);
      window.removeEventListener("storage", onChange);
    };
  }, []);
  const raw = useSyncExternalStore(subscribe, () => read(key), () => null);
  const state = useMemo(() => parseTabs(raw), [raw]);

  const change = useCallback((next: (current: Stored) => Stored) => write(key, JSON.stringify(next(parseTabs(read(key))))), [key]);

  const update = useCallback(
    (id: string, patch: Partial<Omit<QueryTab, "id">>) =>
      change((s) => ({ ...s, tabs: s.tabs.map((t) => (t.id === id ? { ...t, ...patch } : t)) })),
    [change],
  );

  /** Opens a new tab (made active) with the given context and statement; returns its id. */
  const add = useCallback(
    (from?: Partial<QueryTab>) => {
      const id = `q${Date.now().toString(36)}${Math.floor(Math.random() * 1e4)}`;
      change((s) => {
        const tab = {
          ...newTab(id, nextNumber(s.tabs)),
          target: from?.target ?? null,
          catalog: from?.catalog ?? "",
          schema: from?.schema ?? "",
          sql: from?.sql ?? "",
          ...(from?.title ? { title: from.title } : {}),
        };
        return { tabs: [...s.tabs, tab], active: id };
      });
      return id;
    },
    [change],
  );

  const close = useCallback(
    (id: string) =>
      change((s) => {
        const index = s.tabs.findIndex((t) => t.id === id);
        const tabs = s.tabs.filter((t) => t.id !== id);
        if (tabs.length === 0) return DEFAULT;
        const active = s.active === id ? tabs[Math.max(0, index - 1)]!.id : s.active;
        return { tabs, active };
      }),
    [change],
  );

  const select = useCallback((id: string) => change((s) => ({ ...s, active: id })), [change]);

  const active = state.tabs.find((t) => t.id === state.active) ?? state.tabs[0]!;
  return { tabs: state.tabs, active, update, add, close, select };
}

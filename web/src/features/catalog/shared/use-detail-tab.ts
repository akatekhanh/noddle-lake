"use client";

import { useUrlState } from "@/lib/url-state";

/** The active tab of a detail pane (?tab=). Switching pushes history and closes any drawer. */
export function useDetailTab<T extends string>(tabs: readonly T[], fallback: T) {
  const { get, patch } = useUrlState();
  const raw = get("tab");
  const tab = raw !== null && (tabs as readonly string[]).includes(raw) ? (raw as T) : fallback;
  const setTab = (next: string) => patch({ tab: next === fallback ? null : next, drawer: null }, "push");
  return [tab, setTab] as const;
}

/** An open slide-over (?drawer=). Opening pushes history; closing replaces it. */
export function useDrawer() {
  const { get, patch } = useUrlState();
  return {
    drawer: get("drawer"),
    open: (value: string) => patch({ drawer: value }, "push"),
    close: () => patch({ drawer: null }, "replace"),
  };
}

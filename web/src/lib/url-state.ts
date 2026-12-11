"use client";

import { usePathname, useRouter, useSearchParams } from "next/navigation";
import { useCallback } from "react";

// The URL is the single source of truth for navigable UI state: tabs, open
// drawers, table paging and sorting. History rules:
//   push    - opening a drawer, switching a tab (Back undoes it);
//   replace - closing a drawer, typing a filter, paging, sorting.
// A patch applies all its keys at once (e.g. a tab switch also clears the
// drawer). `null` removes a key.
export type UrlPatch = Record<string, string | null>;
export type HistoryMode = "push" | "replace";

// Patches issued before the router commits the previous one start from it,
// so rapid back-to-back updates never clobber each other.
let pendingSearch: string | null = null;

export function applyPatch(search: string, patch: UrlPatch): string {
  const params = new URLSearchParams(search);
  for (const [key, value] of Object.entries(patch)) {
    if (value === null || value === "") params.delete(key);
    else params.set(key, value);
  }
  const query = params.toString();
  return query ? `?${query}` : "";
}

export function useUrlState() {
  const router = useRouter();
  const pathname = usePathname();
  const searchParams = useSearchParams();

  const get = useCallback((key: string) => searchParams.get(key), [searchParams]);

  const patch = useCallback(
    (changes: UrlPatch, mode: HistoryMode = "replace") => {
      const base = pendingSearch ?? window.location.search;
      const next = applyPatch(base, changes);
      pendingSearch = next;
      setTimeout(() => {
        pendingSearch = null;
      }, 0);
      const href = `${pathname}${next}`;
      if (mode === "push") router.push(href, { scroll: false });
      else router.replace(href, { scroll: false });
    },
    [pathname, router],
  );

  return { get, patch, searchParams };
}

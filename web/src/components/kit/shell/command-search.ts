"use client";

import { createContext, useContext, useEffect, useState } from "react";
import type { CommandItem } from "./command-palette";

/**
 * An asynchronous source of command palette results, e.g. catalog object
 * search. A console provides one with <CommandSearchContext.Provider>; the
 * palette asks it as the user types (debounced, the previous request
 * aborted) and shows its items under `group`, unfiltered.
 */
export type CommandSearchSource = {
  /** Section heading ("Objects"). */
  group: string;
  /** Shortest query the source is asked for (default 2). */
  minLength?: number;
  search: (query: string, signal: AbortSignal) => Promise<CommandItem[]>;
};

export const CommandSearchContext = createContext<CommandSearchSource | null>(null);

export type RemoteResults = { items: CommandItem[]; loading: boolean; failed: boolean };

const IDLE: RemoteResults = { items: [], loading: false, failed: false };

/** The context source's results for `query` (150 ms debounce). */
export function useCommandSearch(query: string, delayMs = 150): RemoteResults & { group: string | null } {
  const source = useContext(CommandSearchContext);
  const [state, setState] = useState<{ query: string; results: RemoteResults }>({ query: "", results: IDLE });
  const trimmed = query.trim();
  const asks = Boolean(source) && trimmed.length >= (source?.minLength ?? 2);

  useEffect(() => {
    if (!source || !asks) return undefined;
    const controller = new AbortController();
    const timer = window.setTimeout(() => {
      setState({ query: trimmed, results: { items: [], loading: true, failed: false } });
      source
        .search(trimmed, controller.signal)
        .then((items) => {
          if (!controller.signal.aborted) setState({ query: trimmed, results: { items, loading: false, failed: false } });
        })
        .catch(() => {
          if (!controller.signal.aborted) setState({ query: trimmed, results: { items: [], loading: false, failed: true } });
        });
    }, delayMs);
    return () => {
      controller.abort();
      window.clearTimeout(timer);
    };
  }, [source, asks, trimmed, delayMs]);

  if (!source || !asks) return { ...IDLE, group: source?.group ?? null };
  // Until the debounce fires, the last answer is for another query: show it as loading.
  const current = state.query === trimmed ? state.results : { items: state.results.items, loading: true, failed: false };
  return { ...current, group: source.group };
}

"use client";

import { Search } from "lucide-react";
import { useMemo } from "react";
import type { CommandItem, CommandSearchSource } from "@/components/kit";
import { searchObjects } from "./api";
import { matchNote, resultHref, resultIcon, searchHref, TYPE_LABEL } from "./results";

/** Results the palette shows; the rest are a click away on the search page. */
export const PALETTE_RESULTS = 8;

/**
 * The command palette's "Objects" source for the workspace console at
 * `root`: searchObjects as the user types, each result with its object icon
 * and type, then "See all results" (the search page).
 */
export function objectSearchSource(root: string): CommandSearchSource {
  return {
    group: "Objects",
    minLength: 2,
    async search(query, signal) {
      const { results } = await searchObjects({ q: query, maxResults: PALETTE_RESULTS }, signal);
      const items: CommandItem[] = results.map((r) => ({
        id: `object:${r.type}:${r.full_name}`,
        label: r.full_name,
        group: "Objects",
        href: resultHref(root, r),
        icon: resultIcon(r),
        hint: [TYPE_LABEL[r.type], matchNote(r)].filter(Boolean).join(" · "),
      }));
      items.push({
        id: "object:all",
        label: results.length ? `See all results for "${query}"` : `Search all objects for "${query}"`,
        group: "Objects",
        href: searchHref(root, query),
        icon: Search,
      });
      return items;
    },
  };
}

/** objectSearchSource for `root`, stable across renders. */
export function useObjectSearchSource(root: string): CommandSearchSource {
  return useMemo(() => objectSearchSource(root), [root]);
}

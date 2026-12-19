"use client";

import { useQueryClient, type InfiniteData } from "@tanstack/react-query";
import { useEffect, useMemo, useReducer } from "react";
import { OBJECT_KINDS } from "../paths";
import { loadedRows, type Page } from "../paging";
import { NO_HITS, type TreeHits } from "./tree-context";

// The tree's plain filter searches every node loaded so far - schemas and
// tables of catalogs opened earlier, even when collapsed now - by reading
// the shared query cache (the paged listings and the volume, function and
// model lists). A match marks its catalog and schema as hits, so the tree
// shows and opens the way down to it. Nothing is fetched for the search.

type Named = { name?: string };
type Entry = readonly [readonly unknown[], unknown];

function names(data: unknown): string[] {
  const rows: Named[] | undefined = Array.isArray(data) ? (data as Named[]) : loadedRows(data as InfiniteData<Page<Named>> | undefined);
  return (rows ?? []).flatMap((row) => (row.name ? [row.name] : []));
}

/**
 * Catalogs and schemas with a loaded descendant whose name contains
 * `filter` (lower-cased). Keys: ["catalog", c, "schemas", "pages"],
 * ["catalog", c, "schema", s, "tables", "pages"], ["catalog", c, "schema", s, <volume|function|model>].
 */
export function loadedHits(entries: readonly Entry[], filter: string): TreeHits {
  if (filter === "" || filter.includes(".")) return NO_HITS;
  const catalogs = new Set<string>();
  const schemas = new Set<string>();
  const matches = (data: unknown) => names(data).some((name) => name.toLowerCase().includes(filter));
  for (const [key, data] of entries) {
    if (key[0] !== "catalog" || typeof key[1] !== "string" || data === undefined) continue;
    const catalog = key[1];
    if (key[2] === "schemas" && key[3] === "pages" && key.length === 4) {
      if (matches(data)) catalogs.add(catalog);
      continue;
    }
    if (key[2] !== "schema" || typeof key[3] !== "string") continue;
    const tables = key[4] === "tables" && key[5] === "pages" && key.length === 6;
    const objects = key.length === 5 && (OBJECT_KINDS as readonly unknown[]).includes(key[4]);
    if ((tables || objects) && matches(data)) {
      catalogs.add(catalog);
      schemas.add(`${catalog}.${key[3]}`);
    }
  }
  return { catalogs, schemas };
}

/** loadedHits over the live query cache, recomputed as listings arrive. */
export function useLoadedHits(filter: string): TreeHits {
  const client = useQueryClient();
  const [version, bump] = useReducer((n: number) => n + 1, 0);
  const active = filter !== "" && !filter.includes(".");
  useEffect(() => {
    if (!active) return;
    return client.getQueryCache().subscribe((event) => {
      if (event.type === "updated" && event.action.type === "success") bump();
    });
  }, [client, active]);
  return useMemo(
    () => (active ? loadedHits(client.getQueriesData({ queryKey: ["catalog"] }), filter) : NO_HITS),
    // eslint-disable-next-line react-hooks/exhaustive-deps -- version re-reads the cache
    [client, filter, active, version],
  );
}

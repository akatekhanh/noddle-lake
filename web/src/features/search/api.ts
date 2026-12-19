import { http, unwrap } from "@/lib/api/client";
import type { components } from "@/lib/api/schema";

// searchObjects (phase 14; business-spec catalog_search): catalogs, schemas,
// tables, views, volumes, functions, models, serving endpoints and vector
// indexes by name, comment and column names, already trimmed to what the
// caller may browse and ranked by the server.

export type SearchResult = components["schemas"]["SearchResult"];
export type SearchResults = components["schemas"]["SearchResults"];
export type SearchType = SearchResult["type"];

export const SEARCH_TYPES: readonly SearchType[] = [
  "catalog",
  "schema",
  "table",
  "view",
  "volume",
  "function",
  "registered_model",
  "serving_endpoint",
  "vector_index",
];

export type SearchParams = { q: string; types?: readonly SearchType[]; maxResults?: number };

export async function searchObjects({ q, types, maxResults }: SearchParams, signal?: AbortSignal): Promise<SearchResults> {
  return unwrap(
    await http().GET("/1.0/lake/search", {
      params: { query: { q, types: types?.length ? types.join(",") : undefined, max_results: maxResults } },
      signal,
    }),
  );
}

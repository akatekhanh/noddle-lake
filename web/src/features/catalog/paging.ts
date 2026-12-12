import { useInfiniteQuery, type InfiniteData } from "@tanstack/react-query";
import { listCatalogsPage, listSchemasPage, listTablesPage } from "@/lib/api/endpoints/catalog";
import type { CatalogInfo, SchemaInfo, TableInfo } from "@/lib/api/types";
import { catalogKeys } from "./queries";

// Paged Unity Catalog listings for lists and trees that may hold thousands
// of securables: one request of LIST_PAGE_SIZE rows at a time, more on
// "Load more". The keys sit under the full-list keys, so the invalidations
// after a write (catalogKeys.list(), catalogKeys.schemas(c)) refresh them too.

/** Rows per request (listTables caps max_results at 50). */
export const LIST_PAGE_SIZE = 50;
/** Requests one "page" may follow through empty, filtered-out pages. */
export const MAX_HOPS = 5;

export type Page<T> = { items: T[]; next?: string };
type FetchPage<T> = (pageToken: string | undefined, maxResults: number) => Promise<Page<T>>;

/**
 * One visible page. AC-LIST-01 lets the server return an empty (or short)
 * page while next_page_token is set - its rows were filtered out by the
 * caller's privileges - so keep following the token until `size` rows are
 * in hand, the listing ends, or MAX_HOPS requests were made.
 */
export async function fillPage<T>(fetchPage: FetchPage<T>, start: string | undefined, size = LIST_PAGE_SIZE): Promise<Page<T>> {
  const items: T[] = [];
  let token = start;
  for (let hop = 0; hop < MAX_HOPS; hop += 1) {
    const page = await fetchPage(token, size);
    items.push(...page.items);
    token = page.next || undefined;
    if (!token || items.length >= size) break;
  }
  return { items, next: token };
}

export const pagedKeys = {
  catalogs: () => [...catalogKeys.list(), "pages"] as const,
  schemas: (catalog: string) => [...catalogKeys.schemas(catalog), "pages"] as const,
  tables: (catalog: string, schema: string) => [...catalogKeys.tables(catalog, schema), "pages"] as const,
};

/** Rows of every loaded page, in order. */
export function loadedRows<T>(data: InfiniteData<Page<T>> | undefined): T[] | undefined {
  return data?.pages.flatMap((page) => page.items);
}

function usePaged<T>(queryKey: readonly unknown[], fetchPage: FetchPage<T>, enabled: boolean) {
  const query = useInfiniteQuery({
    queryKey,
    queryFn: ({ pageParam }) => fillPage(fetchPage, pageParam),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (last: Page<T>) => last.next,
    enabled,
  });
  return {
    ...query,
    rows: loadedRows(query.data),
    /** More rows exist on the server than are loaded. */
    hasMore: query.hasNextPage,
    loadMore: () => void query.fetchNextPage(),
  };
}

export type PagedList<T> = ReturnType<typeof usePaged<T>>;

export function useCatalogPages(enabled = true): PagedList<CatalogInfo> {
  return usePaged(pagedKeys.catalogs(), listCatalogsPage, enabled);
}

export function useSchemaPages(catalog: string): PagedList<SchemaInfo> {
  return usePaged(pagedKeys.schemas(catalog), (token, max) => listSchemasPage(catalog, token, max), catalog !== "");
}

export function useTablePages(catalog: string, schema: string): PagedList<TableInfo> {
  return usePaged(pagedKeys.tables(catalog, schema), (token, max) => listTablesPage(catalog, schema, token, max), catalog !== "" && schema !== "");
}

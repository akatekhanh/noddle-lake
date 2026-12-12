"use client";

import { useQueryClient, type InfiniteData } from "@tanstack/react-query";
import { useMemo } from "react";
import { loadedRows, pagedKeys, type Page } from "@/features/catalog/paging";
import { catalogKeys } from "@/features/catalog/queries";
import { listSchemas, listTables } from "@/lib/api/endpoints/catalog";
import type { CatalogInfo, SchemaInfo, TableInfo } from "@/lib/api/types";
import type { Metadata, Need, TableMeta } from "./suggestions";

// Catalog metadata for completion, read from the react-query cache the
// catalog browser and pickers share (READ METADATA listings): catalog names
// from the pages the side panel loaded, schemas and tables (with columns)
// loaded on demand when a completion needs them. A listing that fails (no
// access, unknown name) counts as empty and is not retried while the
// editor is open.

const STALE_MS = 60_000;

function toTables(tables: TableInfo[]): TableMeta[] {
  return tables.map((t) => ({
    name: t.name,
    columns: (t.columns ?? []).flatMap((c) => (c.name ? [{ name: c.name, type: c.type_text ?? c.type_name ?? undefined }] : [])),
  }));
}

const needId = (need: Need) => (need.kind === "schemas" ? `s:${need.catalog}` : `t:${need.catalog}.${need.schema}`);

/** Stable accessors: `metadata()` reads the cache as it is now, `load(needs)` resolves once the listings are in. */
export function useCatalogMetadata() {
  const client = useQueryClient();
  return useMemo(() => {
    const failed = new Set<string>();
    const inFlight = new Map<string, Promise<void>>();

    const metadata = (): Metadata => ({
      catalogs: loadedRows(client.getQueryData<InfiniteData<Page<CatalogInfo>>>(pagedKeys.catalogs()))?.map((c) => c.name),
      schemas: (catalog) => {
        if (failed.has(`s:${catalog}`)) return [];
        return client.getQueryData<SchemaInfo[]>(catalogKeys.schemas(catalog))?.map((s) => s.name);
      },
      tables: (catalog, schema) => {
        if (failed.has(`t:${catalog}.${schema}`)) return [];
        const tables = client.getQueryData<TableInfo[]>(catalogKeys.tables(catalog, schema));
        return tables ? toTables(tables) : undefined;
      },
    });

    const load = async (needs: Need[]): Promise<void> => {
      const waits = needs.flatMap((need) => {
        const id = needId(need);
        if (failed.has(id)) return [];
        const pending = inFlight.get(id);
        if (pending) return [pending];
        const request =
          need.kind === "schemas"
            ? client.fetchQuery({ queryKey: catalogKeys.schemas(need.catalog), queryFn: () => listSchemas(need.catalog), staleTime: STALE_MS })
            : client.fetchQuery({
                queryKey: catalogKeys.tables(need.catalog, need.schema),
                queryFn: () => listTables(need.catalog, need.schema),
                staleTime: STALE_MS,
              });
        const done = request.then(
          () => undefined,
          () => void failed.add(id),
        ).finally(() => inFlight.delete(id));
        inFlight.set(id, done);
        return [done];
      });
      await Promise.all(waits);
    };

    return { metadata, load };
  }, [client]);
}

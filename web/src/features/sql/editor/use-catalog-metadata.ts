"use client";

import { useQueryClient, type InfiniteData } from "@tanstack/react-query";
import { useCallback, useRef, useState } from "react";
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

export function useCatalogMetadata() {
  const client = useQueryClient();
  const [version, setVersion] = useState(0);
  const failed = useRef(new Set<string>());
  const inFlight = useRef(new Set<string>());

  // Read from the cache on every render (the editor re-renders per keystroke, and `version` after each load).
  void version;
  const metadata: Metadata = {
    catalogs: loadedRows(client.getQueryData<InfiniteData<Page<CatalogInfo>>>(pagedKeys.catalogs()))?.map((c) => c.name),
    schemas: (catalog) => {
      if (failed.current.has(`s:${catalog}`)) return [];
      return client.getQueryData<SchemaInfo[]>(catalogKeys.schemas(catalog))?.map((s) => s.name);
    },
    tables: (catalog, schema) => {
      if (failed.current.has(`t:${catalog}.${schema}`)) return [];
      const tables = client.getQueryData<TableInfo[]>(catalogKeys.tables(catalog, schema));
      return tables ? toTables(tables) : undefined;
    },
  };

  /** Loads the listed metadata; the returned metadata changes once any arrives. */
  const load = useCallback(
    (needs: Need[]) => {
      for (const need of needs) {
        const id = need.kind === "schemas" ? `s:${need.catalog}` : `t:${need.catalog}.${need.schema}`;
        if (inFlight.current.has(id) || failed.current.has(id)) continue;
        inFlight.current.add(id);
        const request =
          need.kind === "schemas"
            ? client.fetchQuery({ queryKey: catalogKeys.schemas(need.catalog), queryFn: () => listSchemas(need.catalog), staleTime: STALE_MS })
            : client.fetchQuery({
                queryKey: catalogKeys.tables(need.catalog, need.schema),
                queryFn: () => listTables(need.catalog, need.schema),
                staleTime: STALE_MS,
              });
        request
          .catch(() => failed.current.add(id))
          .finally(() => {
            inFlight.current.delete(id);
            setVersion((v) => v + 1);
          });
      }
    },
    [client],
  );

  return { metadata, load };
}

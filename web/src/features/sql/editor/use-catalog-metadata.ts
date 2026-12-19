"use client";

import { useQueryClient, type InfiniteData, type QueryClient } from "@tanstack/react-query";
import { useMemo } from "react";
import { loadedRows, pagedKeys, type Page } from "@/features/catalog/paging";
import { metricViewQuery } from "@/features/catalog/metric-view/queries";
import { catalogKeys } from "@/features/catalog/queries";
import { holdsPrivilege } from "@/features/permissions/privileges";
import { permissionKeys } from "@/features/permissions/queries";
import { listSchemas, listTables } from "@/lib/api/endpoints/catalog";
import { METRIC_VIEW_TYPE, type MetricView } from "@/lib/api/endpoints/metric-views";
import type { CatalogInfo, EffectivePermissions, SchemaInfo, TableInfo } from "@/lib/api/types";
import type { Metadata, MetricViewMeta, Need, TableMeta } from "./suggestions";

// Catalog metadata for completion, read from the react-query cache the
// catalog browser and pickers share (READ METADATA listings): catalog names
// from the pages the side panel loaded, schemas and tables (with columns)
// loaded on demand when a completion needs them. A listing that fails (no
// access, unknown name) counts as empty and is not retried while the
// editor is open. Tables are listed only when the caller may browse them;
// a browse-only one, or one whose cached effective permissions lack SELECT,
// is offered locked (last, with a lock). A metric view's dimensions and
// measures come from its definition (getMetricView, the catalog page's cache
// entry), loaded when a statement reads it.

const STALE_MS = 60_000;

function toTables(client: QueryClient, catalog: string, schema: string, tables: TableInfo[]): TableMeta[] {
  return tables.map((t) => {
    const effective = client.getQueryData<EffectivePermissions>(permissionKeys.effective("table", `${catalog}.${schema}.${t.name}`, ""));
    const locked = t.browse_only === true || (effective !== undefined && !holdsPrivilege(effective, "SELECT"));
    return {
      name: t.name,
      columns: (t.columns ?? []).flatMap((c) => (c.name ? [{ name: c.name, type: c.type_text ?? c.type_name ?? undefined }] : [])),
      ...(locked ? { locked } : {}),
      ...(t.table_type === METRIC_VIEW_TYPE ? { metric: true } : {}),
    };
  });
}

const needId = (need: Need) =>
  need.kind === "schemas" ? `s:${need.catalog}` : need.kind === "tables" ? `t:${need.catalog}.${need.schema}` : `m:${need.catalog}.${need.schema}.${need.name}`;

function toMetricView(view: MetricView): MetricViewMeta {
  const field = (f: { name: string; comment?: string | null }) => ({ name: f.name, comment: f.comment });
  return { dimensions: view.spec.dimensions.map(field), measures: view.spec.measures.map(field) };
}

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
        return tables ? toTables(client, catalog, schema, tables) : undefined;
      },
      metricView: (catalog, schema, name) => {
        const full = `${catalog}.${schema}.${name}`;
        if (failed.has(`m:${full}`)) return null;
        const view = client.getQueryData<MetricView>(metricViewQuery(full).queryKey);
        return view ? toMetricView(view) : undefined;
      },
    });

    const load = async (needs: Need[]): Promise<void> => {
      const waits = needs.flatMap((need) => {
        const id = needId(need);
        if (failed.has(id)) return [];
        const pending = inFlight.get(id);
        if (pending) return [pending];
        const request: Promise<unknown> =
          need.kind === "schemas"
            ? client.fetchQuery({ queryKey: catalogKeys.schemas(need.catalog), queryFn: () => listSchemas(need.catalog), staleTime: STALE_MS })
            : need.kind === "tables"
              ? client.fetchQuery({
                  queryKey: catalogKeys.tables(need.catalog, need.schema),
                  queryFn: () => listTables(need.catalog, need.schema),
                  staleTime: STALE_MS,
                })
              : client.fetchQuery({ ...metricViewQuery(`${need.catalog}.${need.schema}.${need.name}`), staleTime: STALE_MS });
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

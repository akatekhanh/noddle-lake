import { useQuery } from "@tanstack/react-query";
import { listConnections } from "@/lib/api/endpoints/external-data";
import type { CatalogInfo, Connection } from "@/lib/api/types";

// Foreign catalogs (ADR-032): read-only mirrors of one database behind a
// POSTGRESQL or MYSQL connection. Their schemas and tables are listed from
// the remote database on demand and read through a SQL warehouse; the
// explorer hides what the server refuses there (create schema or table).

/** Connection types a foreign catalog can mirror. */
export const FOREIGN_CONNECTION_TYPES: readonly string[] = ["POSTGRESQL", "MYSQL"];

/** getCatalog's foreign fields (served before the contract's CatalogInfo lists them). */
type ForeignFields = { connection_name?: string; options?: Record<string, string> };

export type ForeignSource = { connection: string; database: string };

export function isForeignCatalog(info: CatalogInfo | undefined): boolean {
  return info?.catalog_type === "FOREIGN_CATALOG";
}

/**
 * A database instance's catalog (oltp_<instance>, business-spec): a foreign
 * catalog over the instance itself, with no connection. It follows the
 * instance and is dropped with it, never on its own.
 */
export function isInstanceCatalog(info: CatalogInfo | undefined): boolean {
  if (!isForeignCatalog(info)) return false;
  const fields = info as CatalogInfo & ForeignFields & { database_instance_id?: string | null };
  return Boolean(fields.database_instance_id) || !fields.connection_name;
}

/** The connection and database a foreign catalog mirrors, else null. */
export function foreignSource(info: CatalogInfo | undefined): ForeignSource | null {
  if (!isForeignCatalog(info)) return null;
  const fields = info as CatalogInfo & ForeignFields;
  return { connection: fields.connection_name ?? "-", database: fields.options?.database ?? "-" };
}

/** Connections a foreign catalog can be created over. */
export function useForeignConnections(enabled: boolean) {
  return useQuery({
    queryKey: ["catalog", "foreign-connections"],
    queryFn: listConnections,
    enabled,
    staleTime: 60_000,
    select: (connections: Connection[]) => connections.filter((c) => c.name !== undefined && FOREIGN_CONNECTION_TYPES.includes(c.connection_type ?? "")),
  });
}

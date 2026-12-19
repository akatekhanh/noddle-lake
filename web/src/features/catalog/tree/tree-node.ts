import type { ObjectIconKind } from "@/components/patterns";
import type { CatalogInfo } from "@/lib/api/types";

// Node kinds of the catalog tree. Each securable kind draws its ObjectIcon
// (components/patterns) in its object tint (architecture.yaml#ui); folders
// are the typed groups inside a schema (Tables, Views, Volumes...).

export type NodeKind =
  | "catalog"
  | "database"
  | "system_catalog"
  | "foreign_catalog"
  | "schema"
  | "table"
  | "view"
  | "materialized_view"
  | "metric_view"
  | "volume"
  | "function"
  | "model"
  | "column"
  | "folder";

export type TreeNodeInfo = {
  id: string;
  kind: NodeKind;
  name: string;
  /** Dotted full name as typed in SQL (catalog.schema.table). */
  fullName: string;
  /** The node's page in the Catalog explorer, when it has one. */
  href?: string;
  /** Hover details (never stored in Recent). */
  owner?: string | null;
  comment?: string | null;
};

export const KIND_LABEL: Record<NodeKind, string> = {
  catalog: "Managed catalog",
  database: "Database instance catalog",
  system_catalog: "System catalog",
  foreign_catalog: "Foreign catalog",
  schema: "Schema",
  table: "Table",
  view: "View",
  materialized_view: "Materialized view",
  metric_view: "Metric view",
  volume: "Volume",
  function: "Function",
  model: "Model",
  column: "Column",
  folder: "Folder",
};

/** The ObjectIcon kind of a node (folders draw their own glyph). */
export function iconKind(kind: NodeKind): ObjectIconKind | null {
  return kind === "folder" ? null : kind;
}

/** Tree kind of a table from its table_type. */
export type TableKind = "table" | "view" | "materialized_view" | "metric_view";
export type CatalogKind = "catalog" | "database" | "system_catalog" | "foreign_catalog";

export function tableKind(tableType: string | undefined): TableKind {
  if (tableType === "VIEW") return "view";
  if (tableType === "MATERIALIZED_VIEW") return "materialized_view";
  if (tableType === "METRIC_VIEW") return "metric_view";
  return "table";
}

/**
 * Tree kind of a catalog from its catalog_type: managed, system (read-only,
 * listed last) or foreign (a read-only mirror of a database behind a
 * connection; FOREIGN_CATALOG is planned, AC-FED-01).
 */
export function catalogKind(catalogType: string | undefined): CatalogKind {
  if (catalogType === "SYSTEM_CATALOG") return "system_catalog";
  if (catalogType === "FOREIGN_CATALOG") return "foreign_catalog";
  return "catalog";
}

/**
 * Tree kind of a listed catalog: catalogKind, except a database instance's
 * catalog (oltp_<instance>: a foreign catalog with database_instance_id or
 * without a connection), which is a "database".
 */
export function catalogNodeKind(info: Pick<CatalogInfo, "catalog_type" | "connection_name" | "database_instance_id">): CatalogKind {
  const kind = catalogKind(info.catalog_type);
  if (kind === "foreign_catalog" && (info.database_instance_id || !info.connection_name)) return "database";
  return kind;
}

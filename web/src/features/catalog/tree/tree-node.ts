import { Cable, Database, Eye, Folder, Layers, Library, Package, Settings2, SquareFunction, Table2, type LucideIcon } from "lucide-react";

// Node kinds of the catalog tree and their neutral icons (P-UI-01: icons are
// ink or muted; the accent marks only the selected node).

export type NodeKind = "catalog" | "system_catalog" | "foreign_catalog" | "schema" | "table" | "view" | "materialized_view" | "volume" | "function" | "model" | "column";

export type TreeNodeInfo = {
  id: string;
  kind: NodeKind;
  name: string;
  /** Dotted full name as typed in SQL (catalog.schema.table). */
  fullName: string;
  /** The node's page in the Catalog explorer, when it has one. */
  href?: string;
};

export const KIND_ICON: Record<Exclude<NodeKind, "column">, LucideIcon> = {
  catalog: Library,
  system_catalog: Settings2,
  foreign_catalog: Cable,
  schema: Database,
  table: Table2,
  view: Eye,
  materialized_view: Layers,
  volume: Folder,
  function: SquareFunction,
  model: Package,
};

export const KIND_LABEL: Record<NodeKind, string> = {
  catalog: "Managed catalog",
  system_catalog: "System catalog",
  foreign_catalog: "Foreign catalog",
  schema: "Schema",
  table: "Table",
  view: "View",
  materialized_view: "Materialized view",
  volume: "Volume",
  function: "Function",
  model: "Model",
  column: "Column",
};

/** Tree kind of a table from its table_type. */
export function tableKind(tableType: string | undefined): NodeKind {
  if (tableType === "VIEW") return "view";
  if (tableType === "MATERIALIZED_VIEW") return "materialized_view";
  return "table";
}

/**
 * Tree kind of a catalog from its catalog_type: managed, system (read-only,
 * listed last) or foreign (a read-only mirror of a database behind a
 * connection; FOREIGN_CATALOG is planned, AC-FED-01).
 */
export function catalogKind(catalogType: string | undefined): NodeKind {
  if (catalogType === "SYSTEM_CATALOG") return "system_catalog";
  if (catalogType === "FOREIGN_CATALOG") return "foreign_catalog";
  return "catalog";
}

import { Server, Sparkles, type LucideIcon } from "lucide-react";
import type { ReactNode } from "react";
import { ObjectIcon, type ObjectIconKind } from "@/components/patterns";
import { catalogPath, objectPath } from "@/features/catalog/paths";
import { tableKind } from "@/features/catalog/tree/tree-node";
import type { SearchResult, SearchType } from "./api";

// How a search result is shown and where it leads: object icons for
// securables (architecture.yaml#ui), the area's icon for endpoints and
// indexes, which have no object tint.

export const TYPE_LABEL: Record<SearchType, string> = {
  catalog: "Catalog",
  schema: "Schema",
  table: "Table",
  view: "View",
  volume: "Volume",
  function: "Function",
  registered_model: "Model",
  serving_endpoint: "Serving endpoint",
  vector_index: "Vector index",
};

export const TYPE_PLURAL: Record<SearchType, string> = {
  catalog: "Catalogs",
  schema: "Schemas",
  table: "Tables",
  view: "Views",
  volume: "Volumes",
  function: "Functions",
  registered_model: "Models",
  serving_endpoint: "Endpoints",
  vector_index: "Indexes",
};

/** The object icon kind of a securable result; null for endpoints and indexes. */
export function resultIconKind(r: SearchResult): ObjectIconKind | null {
  switch (r.type) {
    case "table":
    case "view":
      return tableKind(r.table_type);
    case "registered_model":
      return "model";
    case "serving_endpoint":
    case "vector_index":
      return null;
    default:
      return r.type;
  }
}

const AREA_ICON: Partial<Record<SearchType, LucideIcon>> = { serving_endpoint: Server, vector_index: Sparkles };

/** The result's icon: its ObjectIcon, or the area's lucide icon. */
export function resultIcon(r: SearchResult, opts: { tile?: boolean; size?: "sm" | "md" } = {}): ReactNode {
  const kind = resultIconKind(r);
  if (kind) return <ObjectIcon kind={kind} size={opts.size ?? "sm"} tile={opts.tile} browseOnly={r.browse_only} />;
  const Icon = AREA_ICON[r.type] ?? Server;
  return opts.tile ? (
    <span className="flex size-7 items-center justify-center rounded-md bg-subtle text-muted">
      <Icon aria-hidden className="size-4" />
    </span>
  ) : (
    <Icon aria-hidden className="size-3.5 text-muted" />
  );
}

/** The console page of a result under the workspace root. */
export function resultHref(root: string, r: SearchResult): string {
  const [catalog, schema] = [r.catalog_name ?? "", r.schema_name ?? ""];
  switch (r.type) {
    case "catalog":
      return catalogPath(root, r.name);
    case "schema":
      return catalogPath(root, catalog, r.name);
    case "table":
    case "view":
      return catalogPath(root, catalog, schema, r.name);
    case "volume":
    case "function":
      return objectPath(root, catalog, schema, r.name, r.type);
    case "registered_model":
      return objectPath(root, catalog, schema, r.name, "model");
    case "serving_endpoint":
      return `${root}/serving/${encodeURIComponent(r.name)}`;
    case "vector_index":
      return `${root}/vector-search/indexes/${encodeURIComponent(r.full_name)}`;
  }
}

/** Why it matched, for a muted line under the name. */
export function matchNote(r: SearchResult): string | null {
  if (r.match === "column" && r.matched_columns.length) {
    const cols = r.matched_columns.join(", ");
    return r.matched_columns.length === 1 ? `Column ${cols}` : `Columns ${cols}`;
  }
  if (r.match === "comment") return "Comment";
  return null;
}

/** The search page of the workspace, optionally for a query. */
export function searchHref(root: string, q?: string): string {
  return q ? `${root}/search?q=${encodeURIComponent(q)}` : `${root}/search`;
}

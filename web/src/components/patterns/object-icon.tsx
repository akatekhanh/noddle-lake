import {
  Box,
  Cable,
  Cloud,
  Columns3,
  Database,
  Eye,
  Gauge,
  HardDrive,
  KeyRound,
  Layers,
  LibraryBig,
  Lock,
  Plug,
  Server,
  Settings2,
  SquareFunction,
  Table2,
  TableProperties,
  type LucideIcon,
} from "lucide-react";
import { cn } from "@/components/kit";

// Securable icons (architecture.yaml#ui rules): one glyph per kind, in the
// kind's object tint (obj-<kind>), optionally on a rounded obj-<kind>-soft
// tile. Tints are for the object's own icon only - never text, buttons or
// status. Kinds without a tint (foreign, system, connection, credential,
// location, metastore, column) stay muted. Class names are spelled out in
// full so Tailwind generates them.

export type ObjectIconKind =
  | "catalog"
  /** A database instance's catalog (oltp_<instance>). */
  | "database"
  | "foreign_catalog"
  | "system_catalog"
  | "schema"
  | "table"
  | "view"
  | "materialized_view"
  /** A metric view (table_type METRIC_VIEW): the view tint, its own glyph. */
  | "metric_view"
  | "volume"
  | "function"
  | "model"
  | "connection"
  | "credential"
  | "location"
  | "metastore"
  | "column";

type Look = { icon: LucideIcon; glyph: string; tile: string; label: string };

const MUTED = { glyph: "text-muted", tile: "bg-subtle" };

const LOOK: Record<ObjectIconKind, Look> = {
  catalog: { icon: LibraryBig, glyph: "text-obj-catalog", tile: "bg-obj-catalog-soft", label: "Catalog" },
  database: { icon: Database, glyph: "text-obj-database", tile: "bg-obj-database-soft", label: "Database catalog" },
  foreign_catalog: { icon: Cable, ...MUTED, label: "Foreign catalog" },
  system_catalog: { icon: Settings2, ...MUTED, label: "System catalog" },
  schema: { icon: Layers, glyph: "text-obj-schema", tile: "bg-obj-schema-soft", label: "Schema" },
  table: { icon: Table2, glyph: "text-obj-table", tile: "bg-obj-table-soft", label: "Table" },
  view: { icon: Eye, glyph: "text-obj-view", tile: "bg-obj-view-soft", label: "View" },
  materialized_view: { icon: TableProperties, glyph: "text-obj-view", tile: "bg-obj-view-soft", label: "Materialized view" },
  metric_view: { icon: Gauge, glyph: "text-obj-view", tile: "bg-obj-view-soft", label: "Metric view" },
  volume: { icon: HardDrive, glyph: "text-obj-volume", tile: "bg-obj-volume-soft", label: "Volume" },
  function: { icon: SquareFunction, glyph: "text-obj-function", tile: "bg-obj-function-soft", label: "Function" },
  model: { icon: Box, glyph: "text-obj-model", tile: "bg-obj-model-soft", label: "Model" },
  connection: { icon: Plug, ...MUTED, label: "Connection" },
  credential: { icon: KeyRound, ...MUTED, label: "Credential" },
  location: { icon: Cloud, ...MUTED, label: "External location" },
  metastore: { icon: Server, ...MUTED, label: "Metastore" },
  column: { icon: Columns3, ...MUTED, label: "Column" },
};

/** Human label of a kind ("Materialized view"). */
export function objectKindLabel(kind: ObjectIconKind): string {
  return LOOK[kind].label;
}

/**
 * The icon kind of a metastore securable type (permissions, audit, search):
 * registered_model -> model, external_location -> location, the credential
 * types -> credential. Unknown types fall back to null.
 */
export function securableIconKind(type: string | null | undefined): ObjectIconKind | null {
  switch ((type ?? "").toLowerCase()) {
    case "catalog":
    case "schema":
    case "table":
    case "view":
    case "materialized_view":
    case "metric_view":
    case "volume":
    case "function":
    case "connection":
    case "metastore":
    case "column":
      return type!.toLowerCase() as ObjectIconKind;
    case "model":
    case "registered_model":
      return "model";
    case "external_location":
    case "location":
      return "location";
    case "credential":
    case "storage_credential":
    case "service_credential":
      return "credential";
    default:
      return null;
  }
}

export type ObjectIconSize = "sm" | "md" | "lg";

// glyph alone / tile box / glyph on a tile / lock badge
const SIZE: Record<ObjectIconSize, { glyph: string; tile: string; tileGlyph: string; badge: string; lock: string }> = {
  sm: { glyph: "size-3.5", tile: "size-5 rounded-[5px]", tileGlyph: "size-3", badge: "-right-1 -bottom-1 size-3", lock: "size-2" },
  md: { glyph: "size-4", tile: "size-7 rounded-md", tileGlyph: "size-4", badge: "-right-1 -bottom-1 size-3.5", lock: "size-2.5" },
  lg: { glyph: "size-5", tile: "size-9 rounded-lg", tileGlyph: "size-[18px]", badge: "-right-1 -bottom-1 size-4", lock: "size-2.5" },
};

type Props = {
  kind: ObjectIconKind;
  /** sm: trees (14px glyph, 20px tile); md: list rows (16 / 28); lg: page headers (20 / 36). */
  size?: ObjectIconSize;
  /** The glyph on a rounded tile of the kind's soft tint. */
  tile?: boolean;
  /** Seen through BROWSE only (or no data access): reduced opacity and a small lock badge. */
  browseOnly?: boolean;
  /** Accessible name; without it the icon is decorative (aria-hidden). */
  label?: string;
  className?: string;
};

/**
 * A securable's icon in its object tint: `<ObjectIcon kind="table" />`,
 * `<ObjectIcon kind="catalog" size="lg" tile />`,
 * `<ObjectIcon kind="schema" tile browseOnly />`.
 */
export function ObjectIcon({ kind, size = "sm", tile = false, browseOnly = false, label, className }: Props) {
  const look = LOOK[kind];
  const dims = SIZE[size];
  const Icon = look.icon;
  const a11y = label ? { role: "img" as const, "aria-label": label } : { "aria-hidden": true as const };
  return (
    <span {...a11y} data-object-kind={kind} className={cn("relative inline-flex shrink-0 items-center justify-center", className)}>
      {tile ? (
        <span className={cn("flex items-center justify-center", dims.tile, look.tile, browseOnly && "opacity-50")}>
          <Icon aria-hidden strokeWidth={2} className={cn(dims.tileGlyph, look.glyph)} />
        </span>
      ) : (
        <Icon aria-hidden className={cn(dims.glyph, look.glyph, browseOnly && "opacity-50")} />
      )}
      {browseOnly ? (
        <span data-object-lock className={cn("absolute flex items-center justify-center rounded-full bg-surface ring-1 ring-border", dims.badge)}>
          <Lock aria-hidden strokeWidth={2.5} className={cn(dims.lock, "text-muted")} />
        </span>
      ) : null}
    </span>
  );
}

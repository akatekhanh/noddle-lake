"use client";

import type { UseQueryResult } from "@tanstack/react-query";
import { ExternalLink } from "lucide-react";
import type { ReactNode } from "react";
import type { SchemaInfo, TableInfo } from "@/lib/api/types";
import { useFunctions, useModels, useVolumes } from "../objects/queries";
import { useSchemaPages, useTablePages, type PagedList } from "../paging";
import type { ObjectKind } from "../paths";
import { useCatalogHref } from "../use-catalog-href";
import { RowAction } from "./tree-actions";
import { nodeId, reach, useTree, type Reach } from "./tree-context";
import { tableKind } from "./tree-node";
import { TreeMore, TreeNote } from "./tree-note";
import { TreeRow } from "./tree-row";

// The lazy levels both trees share: a catalog's schemas load when it is
// expanded; a schema's tables (server paged, "Load more") and its volumes,
// functions and models when it is expanded, grouped into typed folders -
// Tables, Views, Volumes, Functions, Models (only those present, with
// counts). Each tree draws its own schema, table and object rows.

/** How a level that failed to load is shown (a lock for a refusal, else Retry). */
export type LevelFailure = (level: number, error: unknown, onRetry: () => void) => ReactNode;

function levelState<T>(list: PagedList<T>, level: number, failure: LevelFailure) {
  if (list.isPending) return <TreeNote level={level} loading />;
  if (!list.rows) return failure(level, list.error, () => void list.refetch());
  return null;
}

type SchemaProps = {
  catalog: string;
  /** An ancestor matched the filter: every schema shows. */
  under: boolean;
  failure: LevelFailure;
  renderSchema: (schema: SchemaInfo, reach: Reach) => ReactNode;
};

export function SchemaLevel({ catalog, under, failure, renderSchema }: SchemaProps) {
  const tree = useTree();
  const schemas = useSchemaPages(catalog);
  const state = levelState(schemas, 2, failure);
  if (state) return state;
  const rows = schemas.rows!;
  const shown = rows.flatMap((s) => {
    const r = reach(tree, 2, s.name, under, tree.hits.schemas.has(`${catalog}.${s.name}`));
    return r.visible ? [{ schema: s, reach: r }] : [];
  });
  const more = schemas.hasMore ? <TreeMore level={2} noun="schemas" loading={schemas.isFetchingNextPage} onLoadMore={schemas.loadMore} /> : null;
  if (shown.length === 0 && !more) return <TreeNote level={2} text={rows.length === 0 ? "No schemas" : "No matches"} />;
  return (
    <>
      {shown.map(({ schema, reach: r }) => renderSchema(schema, r))}
      {more}
    </>
  );
}

export type FolderKind = "tables" | "views" | ObjectKind;

const FOLDERS: { kind: FolderKind; label: string; tab: string }[] = [
  { kind: "tables", label: "Tables", tab: "tables" },
  { kind: "views", label: "Views", tab: "tables" },
  { kind: "volume", label: "Volumes", tab: "volumes" },
  { kind: "function", label: "Functions", tab: "functions" },
  { kind: "model", label: "Models", tab: "models" },
];

/** A schema object listed by the volume, function or model APIs. */
export type ListedObject = { name: string; kind: ObjectKind; browseOnly: boolean; owner?: string; comment?: string | null };

type Named = { name?: string; browse_only?: boolean; owner?: string; comment?: string | null };

type ObjectProps = {
  catalog: string;
  schema: string;
  under: boolean;
  failure: LevelFailure;
  /** `index` counts the visible tables and views, in order. */
  renderTable: (table: TableInfo, index: number) => ReactNode;
  renderObject: (object: ListedObject) => ReactNode;
};

/** A schema's contents in typed folders (level 3), their objects at level 4. */
export function ObjectLevel({ catalog, schema, under, failure, renderTable, renderObject }: ObjectProps) {
  const tree = useTree();
  const tables = useTablePages(catalog, schema);
  const volumes = useVolumes(catalog, schema);
  const functions = useFunctions(catalog, schema);
  const models = useModels(catalog, schema);
  const state = levelState(tables, 3, failure);
  if (state) return state;
  const rows = tables.rows!;
  const shown = (name: string) => reach(tree, 3, name, under, false).visible;
  // Volumes, functions and models are extras: a failed listing just shows none.
  const extras = (query: UseQueryResult<Named[]>, kind: ObjectKind): ListedObject[] =>
    (query.data ?? []).flatMap((o) => (o.name ? [{ name: o.name, kind, browseOnly: o.browse_only ?? false, owner: o.owner, comment: o.comment }] : []));
  const visibleTables = rows.filter((t) => shown(t.name));
  const groups: Record<FolderKind, ReactNode[]> = { tables: [], views: [], volume: [], function: [], model: [] };
  visibleTables.forEach((table, index) => {
    groups[tableKind(table.table_type) === "table" ? "tables" : "views"].push(renderTable(table, index));
  });
  for (const [query, kind] of [[volumes, "volume"], [functions, "function"], [models, "model"]] as const) {
    for (const object of extras(query, kind)) if (shown(object.name)) groups[kind].push(renderObject(object));
  }
  const more = tables.hasMore ? <TreeMore level={4} noun="tables" loading={tables.isFetchingNextPage} onLoadMore={tables.loadMore} /> : null;
  const present = FOLDERS.filter((f) => groups[f.kind].length > 0);
  const total = present.reduce((n, f) => n + groups[f.kind].length, 0);
  if (total === 0 && !more) {
    const all = rows.length + extras(volumes, "volume").length + extras(functions, "function").length + extras(models, "model").length;
    return <TreeNote level={3} text={all === 0 ? "Nothing here yet" : "No matches"} />;
  }
  // "Load more" ends the Tables folder (or Views, when only views are listed).
  const moreIn: FolderKind | null = !more ? null : groups.tables.length > 0 ? "tables" : groups.views.length > 0 ? "views" : null;
  return (
    <>
      {present.map((folder) => (
        <FolderNode
          key={folder.kind}
          catalog={catalog}
          schema={schema}
          kind={folder.kind}
          label={folder.label}
          tab={folder.tab}
          count={`${groups[folder.kind].length}${tables.hasMore && (folder.kind === "tables" || folder.kind === "views") ? "+" : ""}`}
        >
          {groups[folder.kind]}
          {moreIn === folder.kind ? more : null}
        </FolderNode>
      ))}
      {more && moreIn === null ? <TreeMore level={3} noun="tables" loading={tables.isFetchingNextPage} onLoadMore={tables.loadMore} /> : null}
    </>
  );
}

type FolderProps = { catalog: string; schema: string; kind: FolderKind; label: string; tab: string; count: string; children: ReactNode };

/** A typed folder inside a schema: open by default, toggled by click, Enter and the arrows. */
function FolderNode({ catalog, schema, kind, label, tab, count, children }: FolderProps) {
  const tree = useTree();
  const catalogHref = useCatalogHref();
  const id = nodeId.folder(kind, catalog, schema);
  const expanded = tree.isExpanded(id);
  const href = `${catalogHref(catalog, schema)}${tab === "tables" ? "" : `?tab=${tab}`}`;
  return (
    <TreeRow
      node={{ id, kind: "folder", name: label, fullName: `${catalog}.${schema}` }}
      level={3}
      expandable
      detail={count}
      onActivate={() => tree.setExpanded(id, !expanded)}
      actions={() => <RowAction label={`Open ${label.toLowerCase()} of ${catalog}.${schema}`} icon={ExternalLink} onClick={() => tree.navigate(href)} />}
    >
      {children}
    </TreeRow>
  );
}

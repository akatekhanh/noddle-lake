"use client";

import type { UseQueryResult } from "@tanstack/react-query";
import { isApiError } from "@/lib/api/errors";
import type { TableInfo } from "@/lib/api/types";
import { useFunctions, useModels, useVolumes } from "../objects/queries";
import { useSchemaPages, useTablePages, type PagedList } from "../paging";
import type { ObjectKind } from "../paths";
import { useCatalogHref, useObjectHref } from "../use-catalog-href";
import { nodeId, useTree, visibleUnder } from "./tree-context";
import { TreeItem } from "./tree-item";
import { tableKind, type NodeKind } from "./tree-node";
import { TreeError, TreeMore, TreeNote } from "./tree-note";

// Lazy levels: a catalog's schemas load when it is expanded, a schema's
// tables (server-paged, "Load more") and its volumes, functions and models
// when it is expanded; in sql mode a table lists its columns (they come with
// listTables). Children mount only when their parent is open.

/** A failed level: "No access" for a refusal, else the error with Retry. */
function failure(level: number, error: unknown, onRetry: () => void) {
  if (isApiError(error) && error.code === "PERMISSION_DENIED") return <TreeNote level={level} text="No access" />;
  return <TreeError level={level} text="Could not load" onRetry={onRetry} />;
}

/** Loading, failure or nothing, for a paged level. */
function levelState<T>(list: PagedList<T>, level: number) {
  if (list.isPending) return <TreeNote level={level} loading />;
  if (!list.rows) return failure(level, list.error, () => void list.refetch());
  return null;
}

export function CatalogNode({ name, kind, tabStop }: { name: string; kind: NodeKind; tabStop: boolean }) {
  const tree = useTree();
  const catalogHref = useCatalogHref();
  const id = nodeId.catalog(name);
  return (
    <TreeItem
      node={{ id, kind, name, fullName: name, href: catalogHref(name) }}
      level={1}
      expandable
      muted={kind === "system_catalog"}
      tabStop={tabStop}
      match={tree.path ? tree.path[0] : undefined}
    >
      <SchemaGroup catalog={name} />
    </TreeItem>
  );
}

function SchemaGroup({ catalog }: { catalog: string }) {
  const tree = useTree();
  const schemas = useSchemaPages(catalog);
  const catalogHref = useCatalogHref();
  const state = levelState(schemas, 2);
  if (state) return state;
  const rows = schemas.rows!;
  const visible = rows.filter((s) => visibleUnder(tree, 2, s.name, tree.isExpanded(nodeId.schema(catalog, s.name))));
  const more = schemas.hasMore ? <TreeMore level={2} noun="schemas" loading={schemas.isFetchingNextPage} onLoadMore={schemas.loadMore} /> : null;
  if (visible.length === 0 && !more) return <TreeNote level={2} text={rows.length === 0 ? "No schemas" : "No matches"} />;
  return (
    <>
      {visible.map((schema) => (
        <TreeItem
          key={schema.name}
          node={{ id: nodeId.schema(catalog, schema.name), kind: "schema", name: schema.name, fullName: `${catalog}.${schema.name}`, href: catalogHref(catalog, schema.name) }}
          level={2}
          expandable
          match={tree.path ? tree.path[1] : undefined}
        >
          <ObjectGroup catalog={catalog} schema={schema.name} />
        </TreeItem>
      ))}
      {more}
    </>
  );
}

type Named = { name?: string };

function ObjectGroup({ catalog, schema }: { catalog: string; schema: string }) {
  const tree = useTree();
  const tables = useTablePages(catalog, schema);
  const volumes = useVolumes(catalog, schema);
  const functions = useFunctions(catalog, schema);
  const models = useModels(catalog, schema);
  const state = levelState(tables, 3);
  if (state) return state;
  const rows = tables.rows!;
  // Volumes, functions and models are extras: a failed listing just shows none.
  const extras = (query: UseQueryResult<Named[]>, kind: ObjectKind) => (query.data ?? []).flatMap((o) => (o.name ? [{ name: o.name, kind }] : []));
  const objects = [...extras(volumes, "volume"), ...extras(functions, "function"), ...extras(models, "model")];
  const shown = (name: string) => visibleUnder(tree, 3, name, false);
  const visibleTables = rows.filter((t) => shown(t.name));
  const visibleObjects = objects.filter((o) => shown(o.name));
  const more = tables.hasMore ? <TreeMore level={3} noun="tables" loading={tables.isFetchingNextPage} onLoadMore={tables.loadMore} /> : null;
  if (visibleTables.length === 0 && visibleObjects.length === 0 && !more) {
    return <TreeNote level={3} text={rows.length + objects.length === 0 ? "Nothing here yet" : "No matches"} />;
  }
  return (
    <>
      {visibleTables.map((table) => (
        <TableNode key={table.name} catalog={catalog} schema={schema} table={table} />
      ))}
      {more}
      {visibleObjects.map((object) => (
        <ObjectNode key={`${object.kind}:${object.name}`} catalog={catalog} schema={schema} name={object.name} kind={object.kind} />
      ))}
    </>
  );
}

function TableNode({ catalog, schema, table }: { catalog: string; schema: string; table: TableInfo }) {
  const tree = useTree();
  const catalogHref = useCatalogHref();
  const fullName = `${catalog}.${schema}.${table.name}`;
  const columns = (table.columns ?? []).flatMap((c) => (c.name ? [{ name: c.name, type: c.type_text ?? c.type_name ?? "" }] : []));
  const sql = tree.mode === "sql";
  return (
    <TreeItem
      node={{ id: nodeId.table(catalog, schema, table.name), kind: tableKind(table.table_type), name: table.name, fullName, href: catalogHref(catalog, schema, table.name) }}
      level={3}
      expandable={sql}
      match={tree.path ? tree.path[2] : undefined}
    >
      {columns.length === 0 ? <TreeNote level={4} text="No columns" /> : null}
      {columns.map((column) => (
        <TreeItem
          key={column.name}
          node={{ id: nodeId.column(fullName, column.name), kind: "column", name: column.name, fullName: column.name }}
          level={4}
          expandable={false}
          detail={column.type.toLowerCase()}
          columnType={column.type}
          match=""
        />
      ))}
    </TreeItem>
  );
}

function ObjectNode({ catalog, schema, name, kind }: { catalog: string; schema: string; name: string; kind: ObjectKind }) {
  const tree = useTree();
  const objectHref = useObjectHref();
  return (
    <TreeItem
      node={{ id: nodeId.object(kind, catalog, schema, name), kind, name, fullName: `${catalog}.${schema}.${name}`, href: objectHref(catalog, schema, name, kind) }}
      level={3}
      expandable={false}
      match={tree.path ? tree.path[2] : undefined}
    />
  );
}


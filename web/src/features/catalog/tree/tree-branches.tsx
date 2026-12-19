"use client";

import { isApiError } from "@/lib/api/errors";
import type { TableInfo } from "@/lib/api/types";
import { useCatalogHref, useObjectHref } from "../use-catalog-href";
import { nodeId, useTree } from "./tree-context";
import { TreeItem } from "./tree-item";
import { ObjectLevel, SchemaLevel, type LevelFailure, type ListedObject } from "./tree-levels";
import { tableKind, type NodeKind } from "./tree-node";
import { TreeError, TreeNote } from "./tree-note";

// The Catalog explorer's nodes over the shared lazy levels (tree-levels):
// catalog > schema > typed folders > table / view / volume / function /
// model (> column in sql mode).

/** A refusal names the privilege; any other failure offers Retry. */
function failure(privilege: string): LevelFailure {
  return function lockedOrRetry(level, error, onRetry) {
    if (isApiError(error) && error.code === "PERMISSION_DENIED") return <TreeNote level={level} text={`Locked: needs ${privilege}`} />;
    return <TreeError level={level} text="Could not load" onRetry={onRetry} />;
  };
}

export type CatalogRow = { name: string; kind: NodeKind; browseOnly?: boolean; owner?: string | null; comment?: string | null };

type CatalogProps = { row: CatalogRow; tabStop: boolean; under: boolean };

export function CatalogNode({ row, tabStop, under }: CatalogProps) {
  const tree = useTree();
  const catalogHref = useCatalogHref();
  const { name, kind } = row;
  return (
    <TreeItem
      node={{ id: nodeId.catalog(name), kind, name, fullName: name, href: catalogHref(name), owner: row.owner, comment: row.comment }}
      level={1}
      expandable
      muted={kind === "system_catalog"}
      browseOnly={row.browseOnly ?? false}
      tabStop={tabStop}
      match={tree.path ? tree.path[0] : undefined}
    >
      <SchemaGroup catalog={name} under={under} />
    </TreeItem>
  );
}

function SchemaGroup({ catalog, under }: { catalog: string; under: boolean }) {
  const tree = useTree();
  const catalogHref = useCatalogHref();
  return (
    <SchemaLevel
      catalog={catalog}
      under={under}
      failure={failure("USE CATALOG")}
      renderSchema={(schema, reach) => (
        <TreeItem
          key={schema.name}
          node={{
            id: nodeId.schema(catalog, schema.name),
            kind: "schema",
            name: schema.name,
            fullName: `${catalog}.${schema.name}`,
            href: catalogHref(catalog, schema.name),
            owner: schema.owner,
            comment: schema.comment,
          }}
          level={2}
          expandable
          browseOnly={schema.browse_only}
          match={tree.path ? tree.path[1] : undefined}
        >
          <ObjectGroup catalog={catalog} schema={schema.name} under={reach.under} />
        </TreeItem>
      )}
    />
  );
}

function ObjectGroup({ catalog, schema, under }: { catalog: string; schema: string; under: boolean }) {
  return (
    <ObjectLevel
      catalog={catalog}
      schema={schema}
      under={under}
      failure={failure("USE SCHEMA")}
      renderTable={(table) => <TableNode key={table.name} catalog={catalog} schema={schema} table={table} />}
      renderObject={(object) => <ObjectNode key={`${object.kind}:${object.name}`} catalog={catalog} schema={schema} object={object} />}
    />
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
      node={{
        id: nodeId.table(catalog, schema, table.name),
        kind: tableKind(table.table_type),
        name: table.name,
        fullName,
        href: catalogHref(catalog, schema, table.name),
        owner: table.owner,
        comment: table.comment,
      }}
      level={4}
      expandable={sql}
      browseOnly={table.browse_only}
      match={tree.path ? tree.path[2] : undefined}
    >
      {columns.length === 0 ? <TreeNote level={5} text="No columns" /> : null}
      {columns.map((column) => (
        <TreeItem
          key={column.name}
          node={{ id: nodeId.column(fullName, column.name), kind: "column", name: column.name, fullName: column.name }}
          level={5}
          expandable={false}
          detail={column.type.toLowerCase()}
          columnType={column.type}
          match=""
        />
      ))}
    </TreeItem>
  );
}

function ObjectNode({ catalog, schema, object }: { catalog: string; schema: string; object: ListedObject }) {
  const tree = useTree();
  const objectHref = useObjectHref();
  const { name, kind } = object;
  return (
    <TreeItem
      node={{
        id: nodeId.object(kind, catalog, schema, name),
        kind,
        name,
        fullName: `${catalog}.${schema}.${name}`,
        href: objectHref(catalog, schema, name, kind),
        owner: object.owner,
        comment: object.comment,
      }}
      level={4}
      expandable={false}
      browseOnly={object.browseOnly}
      match={tree.path ? tree.path[2] : undefined}
    />
  );
}

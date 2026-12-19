"use client";

import { useState } from "react";
import type { CatalogRow } from "@/features/catalog/tree/tree-branches";
import { nodeId, useTree } from "@/features/catalog/tree/tree-context";
import { ObjectLevel, SchemaLevel, type LevelFailure, type ListedObject } from "@/features/catalog/tree/tree-levels";
import { tableKind } from "@/features/catalog/tree/tree-node";
import { TreeError, TreeNote } from "@/features/catalog/tree/tree-note";
import { useCatalogHref, useObjectHref } from "@/features/catalog/use-catalog-href";
import { isApiError } from "@/lib/api/errors";
import type { TableInfo } from "@/lib/api/types";
import { browseOnlyReason, lockReason } from "../access/table-access";
import { useListedTableAccess } from "../access/use-table-access";
import { SqlTreeItem } from "./sql-tree-item";

// The SQL tree's nodes over the catalog tree's shared lazy levels (schemas,
// typed folders, objects), with access cues. Only what the API lists is
// shown - an object the caller may not browse never appears. Browse-only
// objects are muted with a lock; a table's SELECT is looked up from its
// effective permissions for the first rows of an opened schema, and for the
// others when hovered.

/** Tables of an opened schema whose access is looked up right away; the rest wait for a hover. */
export const EAGER_TABLES = 20;

const failure: LevelFailure = (level, error, onRetry) =>
  isApiError(error) && error.code === "PERMISSION_DENIED" ? <TreeNote level={level} text="No access" /> : <TreeError level={level} text="Could not load" onRetry={onRetry} />;

type Browsable = { browse_only?: boolean; owner?: string | null };
const browseLock = (row: Browsable | undefined, type: "catalog" | "schema") => (row?.browse_only ? browseOnlyReason(row.owner, type) : null);

export function SqlCatalogNode({ row, tabStop, under }: { row: CatalogRow; tabStop: boolean; under: boolean }) {
  const tree = useTree();
  const catalogHref = useCatalogHref();
  const { name, kind } = row;
  return (
    <SqlTreeItem
      node={{ id: nodeId.catalog(name), kind, name, fullName: name, href: catalogHref(name), owner: row.owner, comment: row.comment }}
      level={1}
      expandable
      muted={kind === "system_catalog"}
      locked={browseLock({ browse_only: row.browseOnly, owner: row.owner }, "catalog")}
      tabStop={tabStop}
      match={tree.path ? tree.path[0] : undefined}
    >
      <SchemaGroup catalog={name} under={under} />
    </SqlTreeItem>
  );
}

function SchemaGroup({ catalog, under }: { catalog: string; under: boolean }) {
  const tree = useTree();
  const catalogHref = useCatalogHref();
  return (
    <SchemaLevel
      catalog={catalog}
      under={under}
      failure={failure}
      renderSchema={(schema, reach) => (
        <SqlTreeItem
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
          locked={browseLock(schema, "schema")}
          match={tree.path ? tree.path[1] : undefined}
        >
          <ObjectLevel
            catalog={catalog}
            schema={schema.name}
            under={reach.under}
            failure={failure}
            renderTable={(table, index) => <TableNode key={table.name} catalog={catalog} schema={schema.name} table={table} eager={index < EAGER_TABLES} />}
            renderObject={(object) => <ObjectNode key={`${object.kind}:${object.name}`} catalog={catalog} schema={schema.name} object={object} />}
          />
        </SqlTreeItem>
      )}
    />
  );
}

function TableNode({ catalog, schema, table, eager }: { catalog: string; schema: string; table: TableInfo; eager: boolean }) {
  const tree = useTree();
  const catalogHref = useCatalogHref();
  const [noticed, setNoticed] = useState(false);
  const fullName = `${catalog}.${schema}.${table.name}`;
  const access = useListedTableAccess(table, fullName, eager || noticed);
  const columns = (table.columns ?? []).flatMap((c) => (c.name ? [{ name: c.name, type: c.type_text ?? c.type_name ?? "" }] : []));
  return (
    <SqlTreeItem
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
      expandable
      queryable
      locked={lockReason(access)}
      onNotice={noticed ? undefined : () => setNoticed(true)}
      match={tree.path ? tree.path[2] : undefined}
    >
      {columns.length === 0 ? <TreeNote level={5} text="No columns" /> : null}
      {columns.map((column) => (
        <SqlTreeItem
          key={column.name}
          node={{ id: nodeId.column(fullName, column.name), kind: "column", name: column.name, fullName: column.name }}
          level={5}
          expandable={false}
          detail={column.type.toLowerCase()}
          columnType={column.type}
          match=""
        />
      ))}
    </SqlTreeItem>
  );
}

function ObjectNode({ catalog, schema, object }: { catalog: string; schema: string; object: ListedObject }) {
  const tree = useTree();
  const objectHref = useObjectHref();
  const { name, kind } = object;
  return (
    <SqlTreeItem
      node={{ id: nodeId.object(kind, catalog, schema, name), kind, name, fullName: `${catalog}.${schema}.${name}`, href: objectHref(catalog, schema, name, kind), owner: object.owner, comment: object.comment }}
      level={4}
      expandable={false}
      locked={object.browseOnly ? browseOnlyReason(object.owner, "table") : null}
      match={tree.path ? tree.path[2] : undefined}
    />
  );
}

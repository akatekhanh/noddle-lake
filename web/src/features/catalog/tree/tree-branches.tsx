"use client";

import { Folder, Library, Table2 } from "lucide-react";
import { isApiError } from "@/lib/api/errors";
import { useCatalogHref } from "../use-catalog-href";
import { useSchemaPages, useTablePages } from "../paging";
import { nodeId, useTree, visibleUnderFilter } from "./tree-context";
import { TreeItem } from "./tree-item";
import { TreeMore, TreeNote } from "./tree-note";

// Lazy levels: a catalog's schemas load when it is expanded, a schema's
// tables when it is expanded (children mount only when open). Each level is
// server-paged (paging.ts) with a "Load more" line at its end.

function failureText(error: unknown): string {
  return isApiError(error) && error.code === "PERMISSION_DENIED" ? "No access" : "Could not load";
}

export function CatalogNode({ catalog, tabStop }: { catalog: string; tabStop: boolean }) {
  const catalogHref = useCatalogHref();
  return (
    <TreeItem id={nodeId.catalog(catalog)} level={1} label={catalog} icon={Library} href={catalogHref(catalog)} expandable tabStop={tabStop}>
      <SchemaGroup catalog={catalog} />
    </TreeItem>
  );
}

function SchemaGroup({ catalog }: { catalog: string }) {
  const tree = useTree();
  const schemas = useSchemaPages(catalog);
  const catalogHref = useCatalogHref();
  if (schemas.isPending) return <TreeNote level={2} loading />;
  if (!schemas.rows) return <TreeNote level={2} text={failureText(schemas.error)} />;
  const rows = schemas.rows;
  const visible = rows.filter((s) => visibleUnderFilter(s.name, tree.filter, tree.isExpanded(nodeId.schema(catalog, s.name))));
  const more = schemas.hasMore ? <TreeMore level={2} noun="schemas" loading={schemas.isFetchingNextPage} onLoadMore={schemas.loadMore} /> : null;
  if (visible.length === 0 && !more) return <TreeNote level={2} text={rows.length === 0 ? "No schemas" : "No matches"} />;
  return (
    <>
      {visible.map((schema) => (
        <TreeItem
          key={schema.name}
          id={nodeId.schema(catalog, schema.name)}
          level={2}
          label={schema.name}
          icon={Folder}
          href={catalogHref(catalog, schema.name)}
          expandable
        >
          <TableGroup catalog={catalog} schema={schema.name} />
        </TreeItem>
      ))}
      {more}
    </>
  );
}

function TableGroup({ catalog, schema }: { catalog: string; schema: string }) {
  const tree = useTree();
  const tables = useTablePages(catalog, schema);
  const catalogHref = useCatalogHref();
  if (tables.isPending) return <TreeNote level={3} loading />;
  if (!tables.rows) return <TreeNote level={3} text={failureText(tables.error)} />;
  const rows = tables.rows;
  const visible = rows.filter((t) => visibleUnderFilter(t.name, tree.filter, false));
  const more = tables.hasMore ? <TreeMore level={3} noun="tables" loading={tables.isFetchingNextPage} onLoadMore={tables.loadMore} /> : null;
  if (visible.length === 0 && !more) return <TreeNote level={3} text={rows.length === 0 ? "No tables" : "No matches"} />;
  return (
    <>
      {visible.map((table) => (
        <TreeItem
          key={table.name}
          id={nodeId.table(catalog, schema, table.name)}
          level={3}
          label={table.name}
          icon={Table2}
          href={catalogHref(catalog, schema, table.name)}
          expandable={false}
        />
      ))}
      {more}
    </>
  );
}

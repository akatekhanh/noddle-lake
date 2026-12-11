"use client";

import { Folder, Library, Table2 } from "lucide-react";
import { isApiError } from "@/lib/api/errors";
import { useCatalogHref } from "../use-catalog-href";
import { useSchemas, useTables } from "../queries";
import { nodeId, useTree, visibleUnderFilter } from "./tree-context";
import { TreeItem } from "./tree-item";
import { TreeNote } from "./tree-note";

// Lazy levels: a catalog's schemas load when it is expanded, a schema's
// tables when it is expanded (children mount only when open).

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
  const schemas = useSchemas(catalog);
  const catalogHref = useCatalogHref();
  if (schemas.isPending) return <TreeNote level={2} loading />;
  if (schemas.isError) return <TreeNote level={2} text={failureText(schemas.error)} />;
  const visible = schemas.data.filter((s) => visibleUnderFilter(s.name, tree.filter, tree.isExpanded(nodeId.schema(catalog, s.name))));
  if (visible.length === 0) return <TreeNote level={2} text={schemas.data.length === 0 ? "No schemas" : "No matches"} />;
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
    </>
  );
}

function TableGroup({ catalog, schema }: { catalog: string; schema: string }) {
  const tree = useTree();
  const tables = useTables(catalog, schema);
  const catalogHref = useCatalogHref();
  if (tables.isPending) return <TreeNote level={3} loading />;
  if (tables.isError) return <TreeNote level={3} text={failureText(tables.error)} />;
  const visible = tables.data.filter((t) => visibleUnderFilter(t.name, tree.filter, false));
  if (visible.length === 0) return <TreeNote level={3} text={tables.data.length === 0 ? "No tables" : "No matches"} />;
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
    </>
  );
}

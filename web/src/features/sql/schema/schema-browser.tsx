"use client";

import { ChevronDown, ChevronRight } from "lucide-react";
import { useState, type ReactNode } from "react";
import { ErrorBanner, Skeleton } from "@/components/kit";
import { LoadMore } from "@/components/kit/load-more";
import { useCatalogPages } from "@/features/catalog/paging";
import { TypeGlyph } from "../results/type-icon";
import { usePickerSchemas, usePickerTables } from "../queries";

// Catalog tree of the SQL editor's side panel: catalogs > schemas > tables >
// columns, each level listed on expand through the Unity Catalog API (shared
// cache with the catalog explorer; catalogs a page at a time). Clicking a
// name inserts it at the editor's cursor; tables insert their full
// three-part name; columns show their type family icon.

type Insert = (text: string) => void;

function Row({
  depth,
  name,
  insertText,
  detail,
  type,
  expanded,
  onToggle,
  onInsert,
}: {
  depth: number;
  name: string;
  insertText: string;
  detail?: string;
  /** Column type: shows its family icon before the name. */
  type?: string;
  expanded?: boolean;
  onToggle?: () => void;
  onInsert: Insert;
}) {
  const Chevron = expanded ? ChevronDown : ChevronRight;
  return (
    <div className="flex items-center gap-1 py-0.5 pr-2" style={{ paddingLeft: `${depth * 12 + 4}px` }}>
      {onToggle ? (
        <button
          type="button"
          aria-label={`${expanded ? "Collapse" : "Expand"} ${insertText}`}
          aria-expanded={expanded}
          onClick={onToggle}
          className="rounded p-0.5 hover:bg-border"
        >
          <Chevron aria-hidden className="size-3.5 text-ink/70" />
        </button>
      ) : type !== undefined ? (
        <span className="flex w-4.5 shrink-0 justify-center">
          <TypeGlyph type={type} className="size-3" />
        </span>
      ) : (
        <span className="w-4.5 shrink-0" />
      )}
      <button
        type="button"
        title={`Insert ${insertText}`}
        aria-label={`Insert ${insertText}`}
        onClick={() => onInsert(insertText)}
        className="min-w-0 truncate text-left font-mono text-xs text-ink hover:text-accent hover:underline"
      >
        {name}
      </button>
      {detail ? <span className="ml-auto shrink-0 font-mono text-[10px] text-muted">{detail}</span> : null}
    </div>
  );
}

function Pending({ depth }: { depth: number }) {
  return (
    <div className="py-1 pr-2" style={{ paddingLeft: `${depth * 12 + 22}px` }}>
      <Skeleton className="h-3 w-24" />
    </div>
  );
}

function Note({ depth, children }: { depth: number; children: ReactNode }) {
  return (
    <p className="py-0.5 pr-2 text-[11px] text-muted" style={{ paddingLeft: `${depth * 12 + 22}px` }}>
      {children}
    </p>
  );
}

function TableNode({ table, onInsert }: { table: { catalog: string; schema: string; name: string; columns: { name: string; type_text?: string }[] }; onInsert: Insert }) {
  const [open, setOpen] = useState(false);
  const full = `${table.catalog}.${table.schema}.${table.name}`;
  return (
    <li>
      <Row depth={2} name={table.name} insertText={full} expanded={open} onToggle={() => setOpen((v) => !v)} onInsert={onInsert} />
      {open ? (
        <ul>
          {table.columns.length === 0 ? <Note depth={3}>No columns</Note> : null}
          {table.columns.map((column) => (
            <li key={column.name}>
              <Row depth={3} name={column.name} insertText={column.name} detail={column.type_text} type={column.type_text ?? ""} onInsert={onInsert} />
            </li>
          ))}
        </ul>
      ) : null}
    </li>
  );
}

function SchemaNode({ catalog, schema, onInsert }: { catalog: string; schema: string; onInsert: Insert }) {
  const [open, setOpen] = useState(false);
  const tables = usePickerTables(open ? catalog : "", open ? schema : "");
  return (
    <li>
      <Row depth={1} name={schema} insertText={`${catalog}.${schema}`} expanded={open} onToggle={() => setOpen((v) => !v)} onInsert={onInsert} />
      {open ? (
        <ul>
          {tables.isPending ? <Pending depth={2} /> : null}
          {tables.error ? <Note depth={2}>Could not list tables.</Note> : null}
          {tables.data?.length === 0 ? <Note depth={2}>No tables</Note> : null}
          {tables.data?.map((t) => (
            <TableNode key={t.name} table={{ catalog, schema, name: t.name, columns: (t.columns ?? []).flatMap((c) => (c.name ? [{ name: c.name, type_text: c.type_text }] : [])) }} onInsert={onInsert} />
          ))}
        </ul>
      ) : null}
    </li>
  );
}

function CatalogNode({ catalog, onInsert }: { catalog: string; onInsert: Insert }) {
  const [open, setOpen] = useState(false);
  const schemas = usePickerSchemas(open ? catalog : "");
  return (
    <li>
      <Row depth={0} name={catalog} insertText={catalog} expanded={open} onToggle={() => setOpen((v) => !v)} onInsert={onInsert} />
      {open ? (
        <ul>
          {schemas.isPending ? <Pending depth={1} /> : null}
          {schemas.error ? <Note depth={1}>Could not list schemas.</Note> : null}
          {schemas.data?.length === 0 ? <Note depth={1}>No schemas</Note> : null}
          {schemas.data?.map((s) => (
            <SchemaNode key={s.name} catalog={catalog} schema={s.name} onInsert={onInsert} />
          ))}
        </ul>
      ) : null}
    </li>
  );
}

export function SchemaBrowser({ onInsert }: { onInsert: Insert }) {
  const catalogs = useCatalogPages();
  return (
    <section aria-label="Schema browser" className="flex flex-col border-b border-border">
      <div className="border-b border-border px-3 py-2">
        <h2 className="text-[13px] font-semibold text-ink">Catalog</h2>
        <p className="text-[11px] text-muted">Click a name to insert it.</p>
      </div>
      <div className="py-1">
        {catalogs.isPending ? <Pending depth={0} /> : null}
        {catalogs.error && !catalogs.rows ? (
          <div className="p-2">
            <ErrorBanner error={catalogs.error} onRetry={() => void catalogs.refetch()} />
          </div>
        ) : null}
        {catalogs.rows?.length === 0 && !catalogs.hasMore ? <Note depth={0}>No catalogs you can browse.</Note> : null}
        <ul aria-label="Catalogs">
          {catalogs.rows?.map((c) => (
            <CatalogNode key={c.name} catalog={c.name} onInsert={onInsert} />
          ))}
        </ul>
        <LoadMore
          compact
          loaded={catalogs.rows?.length ?? 0}
          noun="catalogs"
          hasMore={catalogs.hasMore}
          loading={catalogs.isFetchingNextPage}
          onLoadMore={catalogs.loadMore}
          error={catalogs.isFetchNextPageError ? catalogs.error : undefined}
        />
      </div>
    </section>
  );
}

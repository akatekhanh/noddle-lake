"use client";

import Link from "next/link";
import { Card, Chip, cn, DataTable, EmptyState, InlineCode, type Column } from "@/components/kit";
import { KeyValueList, ObjectIcon, PrincipalChip, RelativeTime } from "@/components/patterns";
import type { MetricView, MetricViewField, MetricViewJoin } from "@/lib/api/endpoints/metric-views";
import { useCatalogHref } from "../use-catalog-href";

// Overview tab of a metric view: its dimensions and measures (name with
// synonyms, expression, comment, and the format of a measure), then what it
// reads - the sources, the filter every query applies, and the joins.

const dash = <span className="text-muted">-</span>;

function nameCell(field: MetricViewField) {
  return (
    <div className="flex min-w-0 flex-col gap-1">
      <span className="font-mono text-[12.5px] font-medium break-all text-ink">{field.name}</span>
      {field.synonyms && field.synonyms.length > 0 ? (
        <span className="flex flex-wrap gap-1" aria-label={`Synonyms of ${field.name}`}>
          {field.synonyms.map((synonym) => (
            <Chip key={synonym} size="sm">
              {synonym}
            </Chip>
          ))}
        </span>
      ) : null}
    </div>
  );
}

const expressionCell = (field: MetricViewField) => <code className="font-mono text-[12px] break-all whitespace-pre-wrap text-foreground">{field.expr}</code>;

/** "currency:USD" -> "currency USD"; number, percent as they are. */
export function formatLabel(format: string | null | undefined): string | null {
  if (!format) return null;
  return format.replace(":", " ");
}

const DIMENSION_COLUMNS: Column<MetricViewField>[] = [
  { id: "name", header: "Name", cell: nameCell, sortValue: (f) => f.name },
  { id: "expr", header: "Expression", cell: expressionCell },
  { id: "comment", header: "Comment", flex: true, cell: (f) => f.comment ?? dash },
];

const MEASURE_COLUMNS: Column<MetricViewField>[] = [
  { id: "name", header: "Name", cell: nameCell, sortValue: (f) => f.name },
  { id: "expr", header: "Expression", cell: expressionCell },
  { id: "format", header: "Format", cell: (f) => (f.format ? <Chip tone="outline">{formatLabel(f.format)}</Chip> : dash), hideBelow: "sm" },
  { id: "comment", header: "Comment", flex: true, cell: (f) => f.comment ?? dash },
];

type FlatJoin = MetricViewJoin & { path: string; depth: number };

/** Joins in reading order, a snowflake's nested joins after their parent. */
export function flattenJoins(joins: readonly MetricViewJoin[] | undefined, parent = "", depth = 0): FlatJoin[] {
  return (joins ?? []).flatMap((join) => {
    const path = parent ? `${parent}.${join.name}` : join.name;
    return [{ ...join, path, depth }, ...flattenJoins(join.joins, path, depth + 1)];
  });
}

const JOIN_COLUMNS: Column<FlatJoin>[] = [
  {
    id: "name",
    header: "Name",
    cell: (j) => (
      <span className={cn("font-mono text-[12.5px] font-medium text-ink", j.depth === 1 && "pl-4", j.depth > 1 && "pl-8")}>
        {j.name}
      </span>
    ),
  },
  { id: "source", header: "Source", cell: (j) => <code className="font-mono text-[12px] break-all text-foreground">{j.source}</code> },
  {
    id: "condition",
    header: "Condition",
    flex: true,
    cell: (j) =>
      j.on ? (
        <code className="font-mono text-[12px] break-all whitespace-pre-wrap text-foreground">ON {j.on}</code>
      ) : j.using && j.using.length > 0 ? (
        <code className="font-mono text-[12px] text-foreground">USING ({j.using.join(", ")})</code>
      ) : (
        dash
      ),
  },
];

function FieldsCard({ title, rows, columns, empty }: { title: string; rows: MetricViewField[]; columns: Column<MetricViewField>[]; empty: string }) {
  return (
    <Card title={title} count={rows.length} flush>
      <DataTable
        aria-label={title}
        columns={columns}
        rows={rows}
        rowKey={(f) => f.name}
        paged={false}
        density="compact"
        urlPrefix={title.toLowerCase()}
        empty={<EmptyState kind="no-data" compact title={empty} />}
      />
    </Card>
  );
}

function SourceLink({ name }: { name: string }) {
  const catalogHref = useCatalogHref();
  const parts = name.split(".");
  const icon = <ObjectIcon kind="table" />;
  if (parts.length !== 3) {
    return (
      <span className="inline-flex max-w-full items-start gap-1.5 font-mono text-[12px] break-all text-ink">
        {icon}
        {name}
      </span>
    );
  }
  return (
    <Link href={catalogHref(parts[0], parts[1], parts[2])} className="inline-flex max-w-full items-start gap-1.5 font-mono text-[12px] break-all text-ink hover:underline">
      {icon}
      {name}
    </Link>
  );
}

export function MetricViewOverview({ view }: { view: MetricView }) {
  const { spec } = view;
  const joins = flattenJoins(spec.joins);
  return (
    <div className="grid gap-4 xl:grid-cols-[minmax(0,3fr)_minmax(0,1fr)]">
      <div className="flex min-w-0 flex-col gap-4">
        <FieldsCard title="Dimensions" rows={spec.dimensions} columns={DIMENSION_COLUMNS} empty="No dimensions" />
        <FieldsCard title="Measures" rows={spec.measures} columns={MEASURE_COLUMNS} empty="No measures" />
        {joins.length > 0 ? (
          <Card title="Joins" count={joins.length} description="Joined as LEFT JOINs to the source." flush>
            <DataTable aria-label="Joins" columns={JOIN_COLUMNS} rows={joins} rowKey={(j) => j.path} paged={false} density="compact" urlPrefix="joins" empty={null} />
          </Card>
        ) : null}
      </div>
      <div className="flex min-w-0 flex-col gap-4">
        <Card title="Reads" description="Queries read these as the caller: each needs SELECT on them.">
          <div className="flex flex-col gap-3">
            <div className="flex flex-col gap-1">
              <span className="text-xs text-muted">Source</span>
              {/^\s*select\b/i.test(spec.source) ? <InlineCode className="break-all whitespace-pre-wrap">{spec.source}</InlineCode> : <SourceLink name={spec.source} />}
            </div>
            {view.sources.length > 0 ? (
              <div className="flex flex-col gap-1">
                <span className="text-xs text-muted">Tables</span>
                <ul aria-label="Sources" className="flex flex-col gap-1">
                  {view.sources.map((source) => (
                    <li key={source}>
                      <SourceLink name={source} />
                    </li>
                  ))}
                </ul>
              </div>
            ) : null}
            <div className="flex flex-col gap-1">
              <span className="text-xs text-muted">Filter</span>
              {spec.filter ? <InlineCode className="break-all whitespace-pre-wrap">{spec.filter}</InlineCode> : <span className="text-xs text-muted">None - every row of the source.</span>}
            </div>
          </div>
        </Card>
        <Card title="About">
          {/* Stacked: in the narrow side column a label column leaves the full name one letter wide. */}
          <KeyValueList
            layout="stacked"
            items={[
              { label: "Full name", value: view.full_name, mono: true, copy: view.full_name },
              { label: "Owner", value: <PrincipalChip name={view.owner} /> },
              { label: "Version", value: spec.version, mono: true },
              {
                label: "Created",
                value: (
                  <>
                    <RelativeTime ms={view.created_at} />
                    {view.created_by ? <span className="text-muted"> by {view.created_by}</span> : null}
                  </>
                ),
              },
              {
                label: "Updated",
                value: view.updated_at ? (
                  <>
                    <RelativeTime ms={view.updated_at} />
                    {view.updated_by ? <span className="text-muted"> by {view.updated_by}</span> : null}
                  </>
                ) : null,
              },
              { label: "Table id", value: view.table_id, mono: true, copy: view.table_id },
            ]}
          />
        </Card>
      </div>
    </div>
  );
}

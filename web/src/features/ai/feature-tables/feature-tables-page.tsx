"use client";

import { Plus, Table2 } from "lucide-react";
import Link from "next/link";
import { useState } from "react";
import { Button, Card, Chip, DataTable, EmptyState, PageBody, PageHeader, Toolbar, type Column } from "@/components/kit";
import { useCatalogHref } from "@/features/catalog/use-catalog-href";
import type { FeatureTable } from "@/lib/api/endpoints/ai";
import { includesText } from "@/lib/format";
import { useUrlState } from "@/lib/url-state";
import { useFeatureTables } from "../queries";
import { CreateFeatureTable } from "./create-feature-table";

type Href = (catalog?: string, schema?: string, table?: string) => string;

function tableHref(catalogHref: Href, fullName: string): string {
  const [catalog, schema, table] = fullName.split(".");
  return catalogHref(catalog, schema, table);
}

function columns(catalogHref: Href): Column<FeatureTable>[] {
  return [
    {
      id: "name",
      header: "Feature table",
      cell: (row) => (
        <Link href={tableHref(catalogHref, row.full_name)} className="font-medium break-all text-ink hover:text-accent hover:underline">
          {row.full_name}
        </Link>
      ),
      sortValue: (row) => row.full_name,
      flags: (row) => (row.timestamp_key ? ["time series"] : []),
    },
    {
      id: "keys",
      header: "Primary keys",
      cell: (row) => (
        <div className="flex flex-wrap gap-1">
          {row.primary_keys.map((k) => (
            <Chip key={k} tone="outline" mono>
              {k}
            </Chip>
          ))}
        </div>
      ),
    },
    { id: "timestamp", header: "Timestamp key", cell: (row) => (row.timestamp_key ? <span className="font-mono text-xs">{row.timestamp_key}</span> : <span className="text-muted">-</span>), hideBelow: "sm" },
    { id: "comment", header: "Comment", flex: true, cell: (row) => row.comment ?? <span className="text-muted">-</span> },
    { id: "owner", header: "Owner", cell: (row) => row.owner ?? "-", sortValue: (row) => row.owner ?? "", hideBelow: "md" },
  ];
}

/**
 * /w/<workspace>/features: catalog tables marked as feature tables (the
 * caller sees those it holds SELECT on), each linking to its catalog page,
 * and create.
 */
export function FeatureTablesPage() {
  const tables = useFeatureTables();
  const catalogHref = useCatalogHref();
  const { get, patch } = useUrlState();
  const [creating, setCreating] = useState(false);
  const q = get("q") ?? "";
  const rows = tables.data?.filter((t) => q === "" || includesText(t.full_name, q) || t.primary_keys.some((k) => includesText(k, q)));

  return (
    <PageBody>
      <PageHeader
        title="Feature tables"
        icon={Table2}
        description="Catalog tables with a primary key, and optionally a timestamp key, for training sets and lookups. Grants, lineage and audit work as for any table."
        actions={
          <Button variant="primary" icon={Plus} onClick={() => setCreating(true)}>
            Create feature table
          </Button>
        }
      />
      <Toolbar search={{ value: q, onChange: (value) => patch({ q: value || null }), placeholder: "Filter by name or key" }} />
      <Card flush>
        <DataTable
          aria-label="Feature tables"
          columns={columns(catalogHref)}
          rows={rows}
          rowKey={(row) => row.full_name}
          error={tables.error}
          onRetry={() => void tables.refetch()}
          defaultSort={{ id: "name", desc: false }}
          empty={
            q ? (
              <EmptyState kind="no-matches" description="No feature table matches this filter." />
            ) : (
              <EmptyState
                kind="no-data"
                title="No feature tables"
                description="Create one, or ask for SELECT on an existing one."
                action={
                  <Button variant="primary" icon={Plus} onClick={() => setCreating(true)}>
                    Create feature table
                  </Button>
                }
              />
            )
          }
        />
      </Card>
      <CreateFeatureTable open={creating} onOpenChange={setCreating} />
    </PageBody>
  );
}

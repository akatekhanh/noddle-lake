"use client";

import { ArrowLeft, ListTree, Plus } from "lucide-react";
import Link from "next/link";
import { useState } from "react";
import { Button, Card, Chip, DataTable, EmptyState, KeyValueList, PageBody, PageHeader, SlideOver, Toolbar, type Column } from "@/components/kit";
import { BrowseOnlyName, ObjectIcon } from "@/components/patterns";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { includesText } from "@/lib/format";
import { useUrlState } from "@/lib/url-state";
import type { FeatureSpec } from "./api";
import { CreateFeatureSpec } from "./create-feature-spec";
import { exampleRequest } from "./feature-spec-form";
import { useFeatureSpecs } from "./queries";

const BROWSE_ONLY = "Browse only - you can see this spec, not serve it. Ask for EXECUTE on it.";

function chips(items: string[]) {
  return (
    <div className="flex flex-wrap gap-1">
      {items.map((item, i) => (
        <Chip key={`${item}-${i}`} tone="outline" mono>
          {item}
        </Chip>
      ))}
    </div>
  );
}

const COLUMNS: Column<FeatureSpec>[] = [
  {
    id: "name",
    header: "Feature spec",
    cell: (row) => (
      <span className="inline-flex min-w-0 items-center gap-1.5">
        <ObjectIcon kind="function" />
        <BrowseOnlyName name={row.full_name} browseOnly={row.browse_only} />
      </span>
    ),
    sortValue: (row) => row.full_name,
    flags: (row) => (row.functions.length > 0 ? ["on-demand"] : []),
  },
  { id: "tables", header: "Lookups", cell: (row) => chips(row.lookups.map((l) => l.table)), hideBelow: "sm" },
  { id: "outputs", header: "Outputs", flex: true, cell: (row) => chips(row.outputs) },
  { id: "owner", header: "Owner", cell: (row) => row.owner, sortValue: (row) => row.owner, hideBelow: "md" },
];

/**
 * /w/<workspace>/features/specs: feature specs the caller may browse
 * (function securables), a detail slide-over and create. A serving endpoint
 * serves one as a served entity of type feature spec.
 */
export function FeatureSpecsPage() {
  const specs = useFeatureSpecs();
  const { root } = useWorkspaceRoute();
  const { get, patch } = useUrlState();
  const [creating, setCreating] = useState(false);
  const [open, setOpen] = useState<FeatureSpec | null>(null);
  const q = get("q") ?? "";
  const rows = specs.data?.filter((s) => q === "" || includesText(s.full_name, q) || s.outputs.some((o) => includesText(o, q)));

  return (
    <PageBody>
      <Link href={`${root}/features`} className="inline-flex items-center gap-1 text-xs text-muted hover:text-foreground">
        <ArrowLeft aria-hidden className="size-3" />
        Feature tables
      </Link>
      <PageHeader
        title="Feature specs"
        icon={ListTree}
        description="Lookups into online feature tables and on-demand SQL functions, answered by feature serving endpoints. A spec is a function of its schema: grant EXECUTE on it, drop it like any function."
        actions={
          <Button variant="primary" icon={Plus} onClick={() => setCreating(true)}>
            Create feature spec
          </Button>
        }
      />
      <Toolbar search={{ value: q, onChange: (value) => patch({ q: value || null }), placeholder: "Filter by name or output" }} />
      <Card flush>
        <DataTable
          aria-label="Feature specs"
          columns={COLUMNS}
          rows={rows}
          rowKey={(row) => row.full_name}
          error={specs.error}
          onRetry={() => void specs.refetch()}
          onRowClick={setOpen}
          defaultSort={{ id: "name", desc: false }}
          empty={
            q ? (
              <EmptyState kind="no-matches" description="No feature spec matches this filter." />
            ) : (
              <EmptyState
                kind="no-data"
                title="No feature specs"
                description="Create one from your feature tables, or ask for READ METADATA on an existing one."
                action={
                  <Button variant="primary" icon={Plus} onClick={() => setCreating(true)}>
                    Create feature spec
                  </Button>
                }
              />
            )
          }
        />
      </Card>
      <CreateFeatureSpec open={creating} onOpenChange={setCreating} />
      <SpecDetail spec={open} onClose={() => setOpen(null)} />
    </PageBody>
  );
}

function SpecDetail({ spec, onClose }: { spec: FeatureSpec | null; onClose: () => void }) {
  if (!spec) return null;
  return (
    <SlideOver open onOpenChange={(o) => (o ? undefined : onClose())} title={spec.full_name} subtitle={spec.comment ?? "Feature spec"}>
      <div className="flex flex-col gap-4">
        {spec.browse_only ? <p className="text-xs text-muted">{BROWSE_ONLY}</p> : null}
        <KeyValueList
          items={[
            { label: "Owner", value: spec.owner },
            { label: "Outputs", value: chips(spec.outputs) },
          ]}
        />
        {spec.lookups.map((l, i) => (
          <section key={`${l.table}-${i}`} aria-label={`Lookup on ${l.table}`} className="flex flex-col gap-1">
            <h3 className="caps">Lookup {i + 1}</h3>
            <KeyValueList
              items={[
                { label: "Feature table", value: l.table, mono: true },
                { label: "Lookup key", value: chips(l.lookup_key) },
                { label: "Features", value: chips(l.features.map((f) => (l.rename?.[f] ? `${f} as ${l.rename[f]}` : f))) },
              ]}
            />
          </section>
        ))}
        {spec.functions.map((f, i) => (
          <section key={`${f.function}-${i}`} aria-label={`Function ${f.function}`} className="flex flex-col gap-1">
            <h3 className="caps">On-demand {i + 1}</h3>
            <KeyValueList
              items={[
                { label: "Function", value: f.function, mono: true },
                { label: "Bindings", value: chips(Object.entries(f.bindings).map(([p, s]) => `${p}=${s}`)) },
                { label: "Output", value: f.output_name, mono: true },
              ]}
            />
          </section>
        ))}
        <section className="flex flex-col gap-1">
          <h3 className="caps">Example request</h3>
          <pre className="overflow-x-auto rounded-md bg-subtle p-2 font-mono text-xs">{exampleRequest(spec.lookups.map((l) => l.lookup_key))}</pre>
          <p className="text-xs text-muted">Sent to a serving endpoint that serves this spec (POST .../serving-endpoints/&lt;name&gt;/invocations, CAN_QUERY).</p>
        </section>
      </div>
    </SlideOver>
  );
}

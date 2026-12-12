"use client";

import { Boxes, Server } from "lucide-react";
import Link from "next/link";
import { useRouter } from "next/navigation";
import { useState } from "react";
import { Button, Card, Chip, DataTable, EmptyState, PageBody, PageHeader, Toolbar, type Column } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { useObjectHref } from "@/features/catalog/use-catalog-href";
import { includesText } from "@/lib/format";
import type { RegisteredModel } from "@/lib/api/types";
import { useUrlState } from "@/lib/url-state";
import { useAllModels } from "../queries";
import { EndpointEditor } from "../serving/endpoint-editor";
import type { EntityDraft } from "../serving/form";
import { servingHref } from "../serving/serving-page";
import { ModelVersionsPanel } from "./model-versions-panel";

/** catalog.schema.model of a listed model. */
function nameOf(model: RegisteredModel): string {
  return model.full_name ?? [model.catalog_name, model.schema_name, model.name].filter(Boolean).join(".");
}

/**
 * /w/<workspace>/models: the registered models the caller may see across
 * every catalog (the catalog's model pages hold the full detail). A row
 * opens its versions and aliases in a slide-over; "Serve" opens the
 * serving endpoint editor on that model.
 */
export function ModelsPage() {
  const models = useAllModels();
  const { root } = useWorkspaceRoute();
  const objectHref = useObjectHref();
  const router = useRouter();
  const { get, patch } = useUrlState();
  const [serving, setServing] = useState<Partial<EntityDraft> | null>(null);
  const open = get("model");
  const q = get("q") ?? "";
  const rows = models.data?.filter((m) => q === "" || includesText(nameOf(m), q) || includesText(m.comment ?? "", q));
  const serve = (model: string, version = "") => setServing({ kind: "model_version", model, version });

  const columns: Column<RegisteredModel>[] = [
    {
      id: "name",
      header: "Model",
      cell: (row) => (
        <Link href={objectHref(row.catalog_name ?? "", row.schema_name ?? "", row.name ?? "", "model")} className="font-medium break-all text-ink hover:text-accent hover:underline">
          {nameOf(row)}
        </Link>
      ),
      sortValue: nameOf,
    },
    {
      id: "aliases",
      header: "Aliases",
      flex: true,
      cell: (row) =>
        (row.aliases ?? []).length === 0 ? (
          <span className="text-muted">-</span>
        ) : (
          <div className="flex flex-wrap gap-1">
            {(row.aliases ?? []).map((a) => (
              <Chip key={a.alias_name} tone="outline" mono>
                @{a.alias_name} v{a.version_num}
              </Chip>
            ))}
          </div>
        ),
    },
    { id: "owner", header: "Owner", cell: (row) => row.owner, sortValue: (row) => row.owner ?? "", hideBelow: "md" },
    {
      id: "actions",
      header: "Actions",
      cell: (row) => (
        <div className="flex gap-1">
          <Button size="sm" variant="ghost" onClick={() => patch({ model: nameOf(row) }, "push")} aria-label={`Versions of ${nameOf(row)}`}>
            Versions
          </Button>
          <Button size="sm" variant="ghost" icon={Server} onClick={() => serve(nameOf(row))} aria-label={`Serve ${nameOf(row)}`}>
            Serve
          </Button>
        </div>
      ),
    },
  ];

  const selected = models.data?.find((m) => nameOf(m) === open);

  return (
    <PageBody>
      <PageHeader
        title="Models"
        icon={Boxes}
        description="Registered models across the catalogs you can see, governed like tables. Create models and versions on a schema's Models tab in the catalog."
      />
      <Toolbar search={{ value: q, onChange: (value) => patch({ q: value || null }), placeholder: "Filter models" }} />
      <Card flush>
        <DataTable
          aria-label="Registered models"
          columns={columns}
          rows={rows}
          rowKey={nameOf}
          error={models.error}
          onRetry={() => void models.refetch()}
          defaultSort={{ id: "name", desc: false }}
          empty={
            q ? (
              <EmptyState kind="no-matches" description="No model matches this filter." />
            ) : (
              <EmptyState
                kind="no-data"
                title="No registered models"
                description="Models appear here once registered in a schema you can use; reading one needs EXECUTE or READ METADATA on it."
              />
            )
          }
        />
      </Card>
      {open ? (
        <ModelVersionsPanel
          name={open}
          model={selected}
          onClose={() => patch({ model: null }, "replace")}
          onServe={(version) => {
            patch({ model: null }, "replace");
            serve(open, version);
          }}
        />
      ) : null}
      <EndpointEditor
        open={serving !== null}
        onOpenChange={(next) => !next && setServing(null)}
        prefill={serving ?? undefined}
        onSaved={(endpoint) => router.push(servingHref(root, endpoint.name))}
      />
    </PageBody>
  );
}

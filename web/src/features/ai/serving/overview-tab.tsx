"use client";

import { Pencil } from "lucide-react";
import Link from "next/link";
import { Button, Card, Chip, DataTable, type Column } from "@/components/kit";
import { FactsCard } from "@/features/catalog/objects/facts";
import { useObjectHref } from "@/features/catalog/use-catalog-href";
import type { ServedEntity, ServingEndpoint } from "@/lib/api/endpoints/ai";
import { formatTimestamp } from "@/lib/format";
import { gatewaySummary } from "./gateway-form";
import { describeEntity, LEVEL_TEXT, trafficOf } from "./model";

function ModelLink({ entity }: { entity: ServedEntity }) {
  const objectHref = useObjectHref();
  const parts = (entity.entity_name ?? "").split(".");
  if (entity.external_model || parts.length !== 3) return <span className="font-mono text-xs break-all">{describeEntity(entity)}</span>;
  const [catalog, schema, model] = parts as [string, string, string];
  return (
    <Link href={objectHref(catalog, schema, model, "model")} className="font-mono text-xs break-all text-ink hover:text-accent hover:underline">
      {describeEntity(entity)}
    </Link>
  );
}

function entityColumns(endpoint: ServingEndpoint): Column<ServedEntity>[] {
  return [
    { id: "name", header: "Name", cell: (row) => <span className="font-medium text-ink">{row.name}</span>, sortValue: (row) => row.name },
    {
      id: "serves",
      header: "Serves",
      flex: true,
      cell: (row) => <ModelLink entity={row} />,
      flags: (row) => (row.external_model ? ["external"] : [...(row.scale_to_zero ? ["scale to zero"] : [])]),
    },
    { id: "size", header: "Compute", cell: (row) => (row.external_model ? <span className="text-muted">provider</span> : (row.compute_size ?? "-")), hideBelow: "sm" },
    { id: "traffic", header: "Traffic", numeric: true, cell: (row) => `${trafficOf(endpoint, row.name)}%`, sortValue: (row) => trafficOf(endpoint, row.name) },
  ];
}

/** Served entities with their traffic, gateway settings at a glance, and the endpoint's facts. */
export function OverviewTab({ endpoint, canManage, onEdit }: { endpoint: ServingEndpoint; canManage: boolean; onEdit: () => void }) {
  const gateway = gatewaySummary(endpoint.config);
  return (
    <div className="flex flex-col gap-4">
      <Card
        title="Served entities"
        description="Each call goes to one entity, picked by the traffic split."
        actions={
          canManage ? (
            <Button size="sm" icon={Pencil} onClick={onEdit}>
              Edit
            </Button>
          ) : null
        }
        flush
      >
        <DataTable aria-label="Served entities" urlPrefix="se_" columns={entityColumns(endpoint)} rows={endpoint.config.served_entities} rowKey={(row) => row.name} empty={null} />
      </Card>
      <div className="grid gap-4 md:grid-cols-2">
        <FactsCard
          facts={[
            { label: "Creator", value: endpoint.creator },
            { label: "Created", value: formatTimestamp(endpoint.created_at) },
            { label: "Your access", value: endpoint.caller_level ? `${endpoint.caller_level} - ${LEVEL_TEXT[endpoint.caller_level]}` : "-" },
            { label: "Model access", value: "EXECUTE on each served model is checked as the creator, not the caller." },
          ]}
        />
        <Card title="Gateway">
          <div className="flex flex-wrap gap-1.5">
            <Chip tone="outline">{endpoint.config.usage_tracking === false ? "usage tracking off" : "usage tracking"}</Chip>
            {endpoint.config.payload_logging ? <Chip tone="outline">payload logging</Chip> : null}
            {endpoint.config.inference_table?.enabled ? <Chip tone="outline">inference table</Chip> : null}
            {gateway.map((line) => (
              <Chip key={line} tone="neutral">
                {line}
              </Chip>
            ))}
          </div>
          {gateway.length === 0 ? <p className="mt-2 text-xs text-muted">No rate limits, fallback or guardrails.</p> : null}
        </Card>
      </div>
    </div>
  );
}

"use client";

import { Card, Chip, EmptyState, ErrorBanner, Select, Skeleton } from "@/components/kit";
import type { Compute } from "@/lib/api/endpoints/compute";
import { useInsightComputes } from "../queries";
import { ComputeHealthPanel } from "./compute-health-panel";
import { WINDOWS } from "./time";

const KIND_LABEL: Record<Compute["kind"], string> = { sql_warehouse: "SQL warehouse", job_pool: "Job pool" };

type Props = { windowMinutes: number; onWindowChange: (minutes: number) => void };

/** Health of every compute the caller can use: warehouses first, then job pools. */
export function HealthSection({ windowMinutes, onWindowChange }: Props) {
  const computes = useInsightComputes();
  const sorted = [...(computes.data ?? [])].sort((a, b) => (a.kind === b.kind ? a.name.localeCompare(b.name) : a.kind === "sql_warehouse" ? -1 : 1));
  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="text-xs text-muted">Reported by the data plane over the agent stream. You need CAN_MONITOR on a compute to see its health.</p>
        <div className="w-full sm:w-40">
          <Select
            aria-label="Health window"
            size="sm"
            value={String(windowMinutes)}
            onValueChange={(value) => onWindowChange(Number(value))}
            options={WINDOWS.map((w) => ({ value: String(w.value), label: w.label }))}
          />
        </div>
      </div>
      {computes.isPending ? <Skeleton className="h-40 w-full" /> : null}
      {computes.error ? <ErrorBanner error={computes.error} onRetry={() => void computes.refetch()} /> : null}
      {computes.data?.length === 0 ? (
        <Card>
          <EmptyState kind="no-data" compact title="No computes" description="There is no warehouse or job pool you can use in this workspace." />
        </Card>
      ) : null}
      {sorted.map((compute) => (
        <Card
          key={compute.id}
          title={compute.name}
          description={`${KIND_LABEL[compute.kind]} - ${compute.engine}`}
          actions={<Chip>{compute.placement}</Chip>}
        >
          <ComputeHealthPanel computeId={compute.id} computeName={compute.name} windowMinutes={windowMinutes} />
        </Card>
      ))}
    </div>
  );
}

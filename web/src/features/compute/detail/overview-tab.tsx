import type { ReactNode } from "react";
import { Card } from "@/components/kit";
import type { Compute } from "@/lib/api/endpoints/compute";
import { formatTimestamp } from "@/lib/format";
import { ENGINE_LABEL, KIND_LABEL, PLACEMENT_LABEL, RUN_MODE_LABEL, sizeLabel } from "../model";
import { SettingsCard } from "./settings-card";

function Fact({ label, children, mono = false }: { label: string; children: ReactNode; mono?: boolean }) {
  return (
    <div className="contents">
      <dt className="text-xs text-muted">{label}</dt>
      <dd className={mono ? "font-mono text-xs break-all text-foreground" : "text-[13px] break-words text-foreground"}>{children}</dd>
    </div>
  );
}

/** The compute's configuration; holders of CAN_MANAGE also get the settings form. */
export function OverviewTab({ compute, canManage }: { compute: Compute; canManage: boolean }) {
  const managed = compute.run_mode === "managed";
  return (
    <div className="grid gap-4 lg:grid-cols-2">
      <Card title="Configuration" description="Engine, kind and run mode are fixed at creation.">
        <dl className="grid grid-cols-1 gap-x-6 gap-y-2.5 sm:grid-cols-[max-content_1fr]">
          <Fact label="Engine">
            {ENGINE_LABEL[compute.engine]} ({compute.engine === "duckdb" ? "native" : "add-on"})
          </Fact>
          <Fact label="Kind">{KIND_LABEL[compute.kind]}</Fact>
          <Fact label="Run mode">{RUN_MODE_LABEL[compute.run_mode]}</Fact>
          {managed ? <Fact label="Placement">{PLACEMENT_LABEL[compute.placement]}</Fact> : null}
          {managed ? <Fact label="Size">{sizeLabel(compute.size)}</Fact> : null}
          {managed ? <Fact label="Max workers">{compute.max_workers ?? "-"}</Fact> : null}
          {managed ? <Fact label="Auto-stop">{compute.auto_stop_minutes ? `${compute.auto_stop_minutes} min idle` : "Never"}</Fact> : null}
          {compute.principal ? (
            <Fact label="Compute principal" mono>
              {compute.principal}
            </Fact>
          ) : null}
          <Fact label="Owner">{compute.owner}</Fact>
          <Fact label="Created">{`${formatTimestamp(compute.created_at)}${compute.created_by ? ` by ${compute.created_by}` : ""}`}</Fact>
          <Fact label="Compute id" mono>
            {compute.id}
          </Fact>
        </dl>
      </Card>
      {canManage ? (
        <SettingsCard key={compute.id} compute={compute} />
      ) : (
        <Card title="Settings">
          <p className="text-xs text-muted">Renaming and resizing need CAN_MANAGE on this compute; its owner and workspace admins have it.</p>
        </Card>
      )}
    </div>
  );
}

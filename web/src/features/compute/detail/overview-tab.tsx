import { Card } from "@/components/kit";
import { KeyValueList, PrincipalChip, RelativeTime } from "@/components/patterns";
import type { Compute } from "@/lib/api/endpoints/compute";
import { formatTimestamp } from "@/lib/format";
import { ENGINE_LABEL, KIND_LABEL, PLACEMENT_LABEL, RUN_MODE_LABEL, sizeLabel } from "../model";
import { SettingsCard } from "./settings-card";

/** The compute's configuration; holders of CAN_MANAGE also get the settings form. */
export function OverviewTab({ compute, canManage }: { compute: Compute; canManage: boolean }) {
  const managed = compute.run_mode === "managed";
  return (
    <div className="grid gap-4 lg:grid-cols-2">
      <Card title="Configuration" description="Engine, kind and run mode are fixed at creation.">
        <KeyValueList
          items={[
            { label: "Engine", value: `${ENGINE_LABEL[compute.engine]} (${compute.engine === "duckdb" ? "native" : "add-on"})` },
            { label: "Kind", value: KIND_LABEL[compute.kind] },
            { label: "Run mode", value: RUN_MODE_LABEL[compute.run_mode] },
            { label: "Placement", value: PLACEMENT_LABEL[compute.placement], show: managed },
            { label: "Size", value: sizeLabel(compute.size), show: managed },
            { label: "Max workers", value: compute.max_workers ?? "-", show: managed },
            { label: "Auto-stop", value: compute.auto_stop_minutes ? `${compute.auto_stop_minutes} min idle` : "Never", show: managed },
            { label: "Compute principal", value: compute.principal, mono: true, copy: compute.principal, show: Boolean(compute.principal) },
            { label: "Last heartbeat", value: <RelativeTime ms={compute.last_heartbeat_at} fallback="never" /> },
            { label: "Owner", value: <PrincipalChip name={compute.owner} /> },
            { label: "Created", value: `${formatTimestamp(compute.created_at)}${compute.created_by ? ` by ${compute.created_by}` : ""}` },
            { label: "Compute id", value: compute.id, mono: true, copy: compute.id },
          ]}
        />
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

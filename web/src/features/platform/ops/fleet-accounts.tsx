"use client";

import { useState } from "react";
import { Button, Card, Chip, DataTable, Dialog, EmptyState, ErrorBanner, Field, Input, Select, useToast, type Column } from "@/components/kit";
import { AccountStatusPill } from "@/features/tenancy/account-status";
import { MODE_LABEL } from "@/features/tenancy/labels";
import type { Fleet, FleetAccount, MaintenanceWindow } from "@/lib/api/endpoints/platform-ops";
import { NameCell, RelativeTime } from "@/components/patterns";
import { useSetFeatureFlag, useUpdateFleetSettings } from "../ops-queries";

const DAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const EVERY = "every";

export function windowLabel(w: MaintenanceWindow): string {
  const day = w.day == null ? "Daily" : DAYS[w.day];
  return `${day} ${String(w.start_hour).padStart(2, "0")}:00 UTC, ${w.hours} h`;
}

type Props = { fleet: Fleet | undefined; error: unknown; onRetry: () => void; now: number };

/** Every account's channel, ring, window, target release and flags; byoc deployments' version and last contact. */
export function FleetAccounts({ fleet, error, onRetry, now }: Props) {
  const [editingId, setEditingId] = useState<string | null>(null);
  // The live row, so a flag change shows as soon as the fleet refetches.
  const editing = fleet?.accounts.find((a) => a.account.id === editingId) ?? null;
  const columns: Column<FleetAccount>[] = [
    {
      id: "account",
      header: "Account",
      flex: true,
      cell: (r) => <NameCell name={<span className="font-mono text-xs break-all">{r.account.name}</span>} secondary={<span>{MODE_LABEL[r.account.deployment_mode]}</span>} />,
      sortValue: (r) => r.account.name,
      flags: (r) => r.feature_flags.filter((f) => f.enabled).map((f) => f.flag),
    },
    { id: "status", header: "Status", hideBelow: "sm", cell: (r) => <AccountStatusPill status={r.account.status} />, sortValue: (r) => r.account.status },
    {
      id: "ring",
      header: "Channel / ring",
      cell: (r) => (
        <div className="flex flex-col">
          <span>
            {r.settings.release_channel} / {r.settings.ring}
          </span>
          <span className="text-[11px] text-muted">target {r.target_release?.version ?? "-"}</span>
        </div>
      ),
      sortValue: (r) => r.settings.ring,
    },
    { id: "window", header: "Maintenance", hideBelow: "md", cell: (r) => windowLabel(r.settings.maintenance_window) },
    {
      id: "deployment",
      header: "Deployment",
      hideBelow: "md",
      cell: (r) =>
        r.account.deployment_mode !== "byoc" ? (
          "-"
        ) : (
          <div className="flex flex-col">
            <span>{r.account.deployment?.version ?? "not reported"}</span>
            <RelativeTime ms={r.account.deployment?.last_seen_at} now={now} fallback="never seen" className="text-[11px] text-muted tabular-nums" />
          </div>
        ),
    },
  ];
  return (
    <>
      <Card flush title="Accounts" description="Click an account to change its channel, ring, maintenance window or feature flags.">
        <DataTable
          aria-label="Fleet accounts"
          columns={columns}
          rows={fleet?.accounts}
          rowKey={(r) => r.account.id}
          error={error}
          onRetry={onRetry}
          onRowClick={(r) => setEditingId(r.account.id)}
          defaultSort={{ id: "account", desc: false }}
          empty={<EmptyState kind="no-data" title="No accounts" />}
        />
      </Card>
      {editing ? <SettingsDialog key={editing.account.id} row={editing} onClose={() => setEditingId(null)} /> : null}
    </>
  );
}

function SettingsDialog({ row, onClose }: { row: FleetAccount; onClose: () => void }) {
  const update = useUpdateFleetSettings(row.account.id);
  const flag = useSetFeatureFlag(row.account.id);
  const { toast } = useToast();
  const s = row.settings;
  const [channel, setChannel] = useState(s.release_channel);
  const [ring, setRing] = useState(s.ring);
  const [day, setDay] = useState(s.maintenance_window.day == null ? EVERY : String(s.maintenance_window.day));
  const [start, setStart] = useState(String(s.maintenance_window.start_hour));
  const [hours, setHours] = useState(String(s.maintenance_window.hours));
  const [newFlag, setNewFlag] = useState("");
  const window: MaintenanceWindow = { day: day === EVERY ? null : Number(day), start_hour: Number(start), hours: Number(hours) };
  const valid = Number.isInteger(window.start_hour) && window.start_hour >= 0 && window.start_hour <= 23 && Number.isInteger(window.hours) && window.hours >= 1 && window.hours <= 24;
  const flagValid = /^[a-z][a-z0-9_]{1,62}$/.test(newFlag);
  return (
    <Dialog
      open
      onOpenChange={(o) => (o ? undefined : onClose())}
      title={`Fleet settings: ${row.account.name}`}
      footer={
        <>
          <Button onClick={onClose}>Close</Button>
          <Button
            variant="primary"
            disabled={!valid}
            loading={update.isPending}
            onClick={() =>
              update.mutate(
                { release_channel: channel, ring, maintenance_window: window },
                {
                  onSuccess: () => {
                    toast({ title: "Fleet settings saved" });
                    onClose();
                  },
                },
              )
            }
          >
            Save
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        {update.error ? <ErrorBanner error={update.error} /> : null}
        {flag.error ? <ErrorBanner error={flag.error} /> : null}
        <div className="grid grid-cols-2 gap-3">
          <Field id="fleet-channel" label="Channel">
            <Select id="fleet-channel" aria-label="Channel" value={channel} onValueChange={(v) => setChannel(v === "preview" ? "preview" : "stable")} options={[{ value: "stable", label: "Stable" }, { value: "preview", label: "Preview" }]} />
          </Field>
          <Field id="fleet-ring" label="Ring">
            <Select id="fleet-ring" aria-label="Ring" value={ring} onValueChange={(v) => setRing(v === "canary" ? "canary" : "general")} options={[{ value: "canary", label: "Canary" }, { value: "general", label: "General" }]} />
          </Field>
        </div>
        <div className="grid grid-cols-3 gap-3">
          <Field id="fleet-day" label="Day (UTC)">
            <Select id="fleet-day" aria-label="Day" value={day} onValueChange={setDay} options={[{ value: EVERY, label: "Every day" }, ...DAYS.map((d, i) => ({ value: String(i), label: d }))]} />
          </Field>
          <Field id="fleet-start" label="Start hour">
            <Input id="fleet-start" type="number" min={0} max={23} value={start} onChange={(e) => setStart(e.target.value)} />
          </Field>
          <Field id="fleet-hours" label="Hours">
            <Input id="fleet-hours" type="number" min={1} max={24} value={hours} onChange={(e) => setHours(e.target.value)} />
          </Field>
        </div>
        <Field id="fleet-flag" label="Feature flags" hint="Lowercase name; click a flag to turn it off.">
          <div className="flex flex-col gap-2">
            <div className="flex flex-wrap gap-1">
              {row.feature_flags.filter((f) => f.enabled).length === 0 ? <span className="text-xs text-muted">None enabled.</span> : null}
              {row.feature_flags
                .filter((f) => f.enabled)
                .map((f) => (
                  <Chip key={f.flag} mono onRemove={() => flag.mutate({ flag: f.flag, enabled: false })} removeLabel={`Disable ${f.flag}`}>
                    {f.flag}
                  </Chip>
                ))}
            </div>
            <div className="flex gap-2">
              <Input id="fleet-flag" className="font-mono" placeholder="new_flag" value={newFlag} onChange={(e) => setNewFlag(e.target.value)} />
              <Button
                disabled={!flagValid}
                loading={flag.isPending}
                onClick={() => flag.mutate({ flag: newFlag, enabled: true }, { onSuccess: () => (setNewFlag(""), toast({ title: `Flag ${newFlag} enabled` })) })}
              >
                Enable
              </Button>
            </div>
          </div>
        </Field>
      </div>
    </Dialog>
  );
}

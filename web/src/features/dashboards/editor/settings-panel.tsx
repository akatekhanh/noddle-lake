"use client";

import { Checkbox, Field, Input, Select, Textarea } from "@/components/kit";
import { RelativeTime } from "@/components/patterns";
import { describeCron, isValidTimezone, parseCron } from "@/features/workflows/cron";
import type { Definition, Refresh } from "../api";
import { useDashboardWarehouses } from "../queries";

// Dashboard settings: the SQL warehouse its datasets run on (one the editor
// holds CAN_USE on; every viewer needs CAN_USE too), a description and the
// refresh schedule. The schedule is checked and shown with its next slot,
// but nothing runs it yet (business-spec dashboards: a seam until a
// data-plane result cache exists).

const NONE = "__none__";

export function SettingsPanel({ def, onChange, nextRefreshAt }: { def: Definition; onChange: (def: Definition) => void; nextRefreshAt?: number | null }) {
  const warehouses = useDashboardWarehouses();
  const refresh = def.refresh ?? null;
  const setRefresh = (patch: Partial<Refresh> | null) => onChange({ ...def, refresh: patch === null ? null : { cron: "0 6 * * *", timezone: "UTC", paused: false, ...refresh, ...patch } });
  const parsed = refresh ? parseCron(refresh.cron) : null;
  const listed = warehouses.data ?? [];
  const current = def.warehouse_id ?? null;
  const options = [
    { value: NONE, label: "None" },
    ...listed.map((w) => ({ value: w.id, label: w.name, hint: w.state })),
    ...(current && !listed.some((w) => w.id === current) ? [{ value: current, label: current, hint: "not usable by you" }] : []),
  ];
  return (
    <div className="flex max-w-2xl flex-col gap-4">
      <Field
        id="dash-warehouse"
        label="SQL warehouse"
        hint={warehouses.isError ? "The warehouses could not be listed." : listed.length === 0 && !warehouses.isPending ? "You hold CAN_USE on no SQL warehouse of this workspace." : "Every query runs here as the viewer; viewers need CAN_USE on it."}
      >
        <Select id="dash-warehouse" aria-label="SQL warehouse" value={current ?? NONE} onValueChange={(v) => onChange({ ...def, warehouse_id: v === NONE ? null : v })} options={options} />
      </Field>
      <Field id="dash-description" label="Description" optional>
        <Textarea id="dash-description" rows={3} value={def.description ?? ""} onChange={(e) => onChange({ ...def, description: e.target.value || null })} />
      </Field>
      <fieldset className="flex flex-col gap-3">
        <legend className="mb-1 text-body font-medium text-ink">Refresh schedule</legend>
        <Checkbox id="dash-refresh" label="Refresh on a schedule" checked={refresh !== null} onChange={(e) => setRefresh(e.target.checked ? {} : null)} />
        {refresh ? (
          <>
            <div className="grid gap-3 sm:grid-cols-2">
              <Field id="dash-cron" label="Cron expression" error={parsed && !parsed.ok ? parsed.error : null}>
                <Input id="dash-cron" mono value={refresh.cron} onChange={(e) => setRefresh({ cron: e.target.value })} />
              </Field>
              <Field id="dash-tz" label="Timezone" error={isValidTimezone(refresh.timezone) ? null : "Not a timezone this browser knows."}>
                <Input id="dash-tz" value={refresh.timezone} onChange={(e) => setRefresh({ timezone: e.target.value })} />
              </Field>
            </div>
            {parsed?.ok ? <p className="text-xs text-muted">{describeCron(parsed.spec, refresh.timezone)}</p> : null}
            <Checkbox id="dash-paused" label="Paused" checked={refresh.paused} onChange={(e) => setRefresh({ paused: e.target.checked })} />
            <p className="text-xs text-muted">
              Scheduled refresh is recorded with the dashboard but does not run queries yet; viewers always run them when they open it.
              {nextRefreshAt ? (
                <>
                  {" "}
                  Next slot of the published schedule: <RelativeTime ms={nextRefreshAt} />.
                </>
              ) : null}
            </p>
          </>
        ) : null}
      </fieldset>
    </div>
  );
}

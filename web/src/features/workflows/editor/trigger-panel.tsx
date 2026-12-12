"use client";

import { Plus } from "lucide-react";
import { useMemo, useState } from "react";
import { Button, Card, Chip, cn, Field, Input } from "@/components/kit";
import { lakeTableName, LakeTablePicker, NO_TABLE, type LakeTable } from "@/features/oltp/shared/lake-table-picker";
import type { WorkflowTrigger, WorkflowTriggerKind } from "@/lib/api/endpoints/workflows";
import { describeCron, describeInterval, isValidTimezone, nextRuns, parseCron } from "../cron";
import { makeTrigger } from "../model";

type Props = { trigger: WorkflowTrigger; onChange: (trigger: WorkflowTrigger) => void; error?: string; disabled?: boolean };

const KINDS: { value: WorkflowTriggerKind; label: string; hint: string }[] = [
  { value: "manual", label: "Manual", hint: "Runs only when someone clicks Run now or calls runWorkflow." },
  { value: "cron", label: "Schedule", hint: "Runs on a cron schedule in a timezone. A paused or missed schedule runs once on resume." },
  { value: "table_update", label: "Table update", hint: "Runs after a new snapshot of a watched table commits." },
];

function timezones(): string[] {
  try {
    return Intl.supportedValuesOf("timeZone");
  } catch {
    return ["UTC"];
  }
}

/** IANA zone names the browser knows, for the timezone suggestions. */
const ZONES = timezones();

function formatIn(ms: number, timezone: string): string {
  return new Intl.DateTimeFormat(undefined, { timeZone: timezone, dateStyle: "medium", timeStyle: "short" }).format(ms);
}

/** Words and the next three run times for a cron and timezone, or why there are none. */
export function CronPreview({ cron, timezone }: { cron: string; timezone: string }) {
  // The preview counts from when the panel opened; it is a preview, not a clock.
  const [now] = useState(() => Date.now());
  const preview = useMemo(() => {
    const parsed = parseCron(cron);
    if (!parsed.ok) return { error: parsed.error };
    if (!isValidTimezone(timezone)) return { error: `Unknown timezone ${timezone}.` };
    return { text: describeCron(parsed.spec, timezone), next: nextRuns(parsed.spec, timezone, now, 3) };
  }, [cron, timezone, now]);
  if (cron.trim() === "") return <p className="text-xs text-muted">Enter a cron expression, for example 0 6 * * * for 06:00 every day.</p>;
  if (preview.error) {
    return (
      <p role="alert" className="text-xs text-destructive">
        {preview.error}
      </p>
    );
  }
  return (
    <div aria-live="polite" className="rounded-md border border-border bg-subtle px-3 py-2 text-xs">
      <p className="font-medium text-ink">{preview.text}</p>
      {preview.next && preview.next.length > 0 ? (
        <p className="mt-0.5 text-muted">Next: {preview.next.map((ms) => formatIn(ms, timezone)).join("; ")}</p>
      ) : (
        <p className="mt-0.5 text-muted">No run in the next two years.</p>
      )}
    </div>
  );
}

function CronFields({ trigger, onChange, disabled }: Props) {
  return (
    <div className="flex flex-col gap-3">
      <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
        <Field id="trigger-cron" label="Cron expression" hint="minute hour day-of-month month day-of-week, or Quartz with seconds first.">
          <Input id="trigger-cron" className="font-mono" disabled={disabled} autoComplete="off" value={trigger.cron ?? ""} onChange={(event) => onChange({ ...trigger, cron: event.target.value })} />
        </Field>
        <Field id="trigger-timezone" label="Timezone">
          <Input
            id="trigger-timezone"
            list="trigger-timezones"
            autoComplete="off"
            disabled={disabled}
            value={trigger.timezone ?? "UTC"}
            onChange={(event) => onChange({ ...trigger, timezone: event.target.value })}
          />
          <datalist id="trigger-timezones">
            {ZONES.map((zone) => (
              <option key={zone} value={zone} />
            ))}
          </datalist>
        </Field>
      </div>
      <CronPreview cron={trigger.cron ?? ""} timezone={trigger.timezone ?? "UTC"} />
    </div>
  );
}

function TableFields({ trigger, onChange, disabled }: Props) {
  const [picked, setPicked] = useState<LakeTable>(NO_TABLE);
  const tables = trigger.tables ?? [];
  const name = lakeTableName(picked);
  const interval = trigger.min_interval_seconds ?? 0;
  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-col gap-1.5">
        <span className="text-xs font-medium text-foreground">Watched tables</span>
        {tables.length === 0 ? (
          <p className="text-xs text-muted">No tables yet.</p>
        ) : (
          <div className="flex flex-wrap gap-1">
            {tables.map((table) => (
              <Chip
                key={table}
                tone="outline"
                mono
                onRemove={disabled ? undefined : () => onChange({ ...trigger, tables: tables.filter((t) => t !== table) })}
                removeLabel={`Stop watching ${table}`}
              >
                {table}
              </Chip>
            ))}
          </div>
        )}
      </div>
      {disabled ? null : (
        <div className="flex flex-col gap-2 sm:flex-row sm:items-end">
          <div className="min-w-0 flex-1">
            <LakeTablePicker id="trigger-table" label="Add a table" value={picked} onChange={setPicked} />
          </div>
          <Button
            icon={Plus}
            disabled={name === "" || tables.includes(name)}
            onClick={() => {
              onChange({ ...trigger, tables: [...tables, name] });
              setPicked(NO_TABLE);
            }}
          >
            Watch table
          </Button>
        </div>
      )}
      <Field id="trigger-interval" label="Minimum interval (s)" hint={describeInterval(interval)}>
        <Input
          id="trigger-interval"
          type="number"
          min={0}
          step={1}
          disabled={disabled}
          value={interval}
          onChange={(event) => onChange({ ...trigger, min_interval_seconds: event.target.valueAsNumber })}
          className="sm:max-w-40"
        />
      </Field>
    </div>
  );
}

/** How the workflow starts: manual, a cron schedule with a preview, or table updates. */
export function TriggerPanel(props: Props) {
  const { trigger, onChange, error, disabled } = props;
  const current = KINDS.find((k) => k.value === trigger.kind) ?? KINDS[0]!;
  const select = (kind: WorkflowTriggerKind) => {
    if (kind === trigger.kind) return;
    if (kind === "cron") onChange(makeTrigger(kind, { cron: "0 6 * * *" }));
    else if (kind === "table_update") onChange(makeTrigger(kind, { tables: [] }));
    else onChange(makeTrigger(kind));
  };
  return (
    <Card title="Trigger" description={current.hint}>
      <div className="flex flex-col gap-4">
        <div role="radiogroup" aria-label="Trigger" className="inline-flex w-fit rounded-md border border-border p-0.5">
          {KINDS.map((kind) => (
            <button
              key={kind.value}
              type="button"
              role="radio"
              aria-checked={trigger.kind === kind.value}
              disabled={disabled}
              onClick={() => select(kind.value)}
              className={cn(
                "h-7 rounded px-3 text-xs font-medium disabled:opacity-60",
                trigger.kind === kind.value ? "bg-accent text-surface" : "text-foreground hover:bg-subtle",
              )}
            >
              {kind.label}
            </button>
          ))}
        </div>
        {trigger.kind === "cron" ? <CronFields {...props} /> : null}
        {trigger.kind === "table_update" ? <TableFields {...props} /> : null}
        {/* A cron's problems already show in its preview. */}
        {error && trigger.kind !== "cron" ? (
          <p role="alert" className="text-xs text-destructive">
            {error}
          </p>
        ) : null}
      </div>
    </Card>
  );
}

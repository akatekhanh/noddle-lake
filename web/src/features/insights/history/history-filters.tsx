"use client";

import { RefreshCw } from "lucide-react";
import { useEffect, useState } from "react";
import { Button, Input, Select } from "@/components/kit";
import type { Compute } from "@/lib/api/endpoints/compute";
import { DEFAULT_RANGE, MIN_DURATIONS, RANGES, STATUS_LABEL, STATUSES, type HistoryParams } from "../model";

const ALL = "__all__";

type Props = {
  params: HistoryParams;
  computes: Compute[] | undefined;
  onChange: (patch: Record<string, string | null>) => void;
  onRefresh: () => void;
};

/** Principal box: applies 400 ms after the last keystroke, or on Enter. */
function PrincipalFilter({ value, onCommit }: { value: string; onCommit: (value: string) => void }) {
  const [draft, setDraft] = useState(value);
  useEffect(() => {
    if (draft.trim() === value) return undefined;
    const timer = window.setTimeout(() => onCommit(draft.trim()), 400);
    return () => window.clearTimeout(timer);
  }, [draft, value, onCommit]);
  return (
    <Input
      aria-label="Principal"
      placeholder="Principal (exact)"
      value={draft}
      onChange={(event) => setDraft(event.target.value)}
      onKeyDown={(event) => {
        if (event.key === "Enter") onCommit(draft.trim());
      }}
      className="h-7 text-xs sm:w-44"
    />
  );
}

/** One row of filters above the history table; they replace history in the URL. */
export function HistoryFilters({ params, computes, onChange, onRefresh }: Props) {
  return (
    <div className="flex flex-wrap items-center gap-2 pb-3">
      <PrincipalFilter key={params.principal ?? ""} value={params.principal ?? ""} onCommit={(value) => onChange({ principal: value || null })} />
      <div className="w-full sm:w-44">
        <Select
          aria-label="Compute"
          size="sm"
          value={params.compute ?? ALL}
          onValueChange={(value) => onChange({ compute: value === ALL ? null : value })}
          options={[{ value: ALL, label: "All computes" }, ...(computes ?? []).map((c) => ({ value: c.id, label: c.name }))]}
        />
      </div>
      {params.view === "failed" ? null : (
        <div className="w-full sm:w-36">
          <Select
            aria-label="Status"
            size="sm"
            value={params.status ?? ALL}
            onValueChange={(value) => onChange({ status: value === ALL ? null : value })}
            options={[{ value: ALL, label: "Any status" }, ...STATUSES.map((s) => ({ value: s, label: STATUS_LABEL[s] }))]}
          />
        </div>
      )}
      <div className="w-full sm:w-36">
        <Select
          aria-label="Time range"
          size="sm"
          value={params.range ?? DEFAULT_RANGE}
          onValueChange={(value) => onChange({ range: value === DEFAULT_RANGE ? null : value })}
          options={RANGES.map((r) => ({ value: r.value, label: r.label }))}
        />
      </div>
      <div className="w-full sm:w-36">
        <Select
          aria-label="Minimum duration"
          size="sm"
          value={params.min ?? "0"}
          onValueChange={(value) => onChange({ min: value === "0" ? null : value })}
          options={MIN_DURATIONS.map((m) => ({ value: m.value, label: m.label }))}
        />
      </div>
      <Button size="sm" variant="ghost" icon={RefreshCw} onClick={onRefresh} className="sm:ml-auto">
        Refresh
      </Button>
    </div>
  );
}

"use client";

import { RotateCw, X } from "lucide-react";
import { useState } from "react";
import { Button, Input, Select, type SelectOption } from "@/components/kit";
import { contract } from "@/generated/contract";
import { AUDIT_WINDOWS, fromLocalInput, hasActiveFilters, toLocalInput, type AuditFilters, type AuditWindowId } from "./filters";

type Props = {
  filters: AuditFilters;
  /** URL patch of the changed filter keys (the caller also resets the page). */
  onChange: (patch: Record<string, string | null>) => void;
  /** Account listing: workspaces to filter by; absent hides the workspace filter. */
  workspaces?: { id: string; name: string }[];
  onRefresh: () => void;
  refreshing: boolean;
};

const ANY = "any";

const OUTCOMES: SelectOption[] = [
  { value: ANY, label: "Any outcome" },
  { value: "success", label: "Success" },
  { value: "failure", label: "Failure" },
];

const ACTIONS_LIST = "audit-actions";

/** Filters of an audit listing: time window, principal, action, outcome and (account only) workspace. */
export function AuditFilterBar({ filters, onChange, workspaces, onRefresh, refreshing }: Props) {
  const workspaceOptions: SelectOption[] | null = workspaces
    ? [{ value: ANY, label: "All workspaces" }, ...workspaces.map((w) => ({ value: w.id, label: w.name }))]
    : null;

  const setWindow = (value: string) => {
    const window = value as AuditWindowId;
    if (window !== "custom") onChange({ window, from: null, to: null });
    // A new custom range starts as the last 24 hours, ready to adjust.
    else onChange({ window, from: filters.from === null ? String(Date.now() - 86_400_000) : String(filters.from) });
  };

  return (
    <div role="group" aria-label="Audit filters" className="flex flex-wrap items-end gap-2 pb-3">
      <div className="w-40">
        <Select aria-label="Time window" value={filters.window} onValueChange={setWindow} options={AUDIT_WINDOWS.map(({ value, label }) => ({ value, label }))} />
      </div>
      {filters.window === "custom" ? (
        <>
          <Input
            type="datetime-local"
            aria-label="From"
            className="w-48"
            value={toLocalInput(filters.from)}
            onChange={(event) => onChange({ from: msParam(fromLocalInput(event.target.value)) })}
          />
          <Input
            type="datetime-local"
            aria-label="To"
            className="w-48"
            value={toLocalInput(filters.to)}
            onChange={(event) => onChange({ to: msParam(fromLocalInput(event.target.value)) })}
          />
        </>
      ) : null}
      <CommitInput key={`p:${filters.principal}`} label="Principal" value={filters.principal} onCommit={(principal) => onChange({ principal })} />
      <CommitInput key={`a:${filters.action}`} label="Action" value={filters.action} list={ACTIONS_LIST} onCommit={(action) => onChange({ action })} />
      <datalist id={ACTIONS_LIST}>
        {contract.auditActions.map((a) => (
          <option key={a.action} value={a.action}>
            {a.service}
          </option>
        ))}
      </datalist>
      <div className="w-36">
        <Select aria-label="Outcome" value={filters.outcome ?? ANY} onValueChange={(value) => onChange({ outcome: value === ANY ? null : value })} options={OUTCOMES} />
      </div>
      {workspaceOptions ? (
        <div className="w-48">
          <Select
            aria-label="Workspace"
            value={filters.workspaceId ?? ANY}
            onValueChange={(value) => onChange({ ws: value === ANY ? null : value })}
            options={workspaceOptions}
          />
        </div>
      ) : null}
      <div className="flex items-center gap-1">
        {hasActiveFilters(filters) ? (
          <Button
            size="sm"
            variant="ghost"
            icon={X}
            onClick={() => onChange({ window: null, from: null, to: null, principal: null, action: null, outcome: null, ws: null })}
          >
            Clear filters
          </Button>
        ) : null}
        <Button size="sm" variant="ghost" icon={RotateCw} loading={refreshing} onClick={onRefresh}>
          Refresh
        </Button>
      </div>
    </div>
  );
}

function msParam(ms: number | null): string | null {
  return ms === null ? null : String(ms);
}

type CommitProps = { label: string; value: string; list?: string; onCommit: (value: string) => void };

/** Text filter that applies on Enter or when it loses focus, not on every keystroke. */
function CommitInput({ label, value, list, onCommit }: CommitProps) {
  const [draft, setDraft] = useState(value);
  const commit = () => {
    const next = draft.trim();
    if (next !== value) onCommit(next);
  };
  return (
    <form
      className="w-full sm:w-44"
      onSubmit={(event) => {
        event.preventDefault();
        commit();
      }}
    >
      <Input
        type="search"
        aria-label={label}
        placeholder={label}
        list={list}
        autoComplete="off"
        value={draft}
        onChange={(event) => setDraft(event.target.value)}
        onBlur={commit}
      />
    </form>
  );
}

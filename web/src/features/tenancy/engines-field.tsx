"use client";

import { AlertTriangle, Check, Lock } from "lucide-react";
import { cn } from "@/components/kit";
import { contract } from "@/generated/contract";
import type { AddOnEngine } from "@/lib/api/types";

const LABEL: Record<string, string> = { duckdb: "DuckDB", spark: "Spark", trino: "Trino" };
const KIND: Record<string, string> = { job_pool: "job pools", sql_warehouse: "SQL warehouses" };
export const ADD_ON_ENGINES: AddOnEngine[] = ["spark", "trino"];

export function engineLabel(id: string): string {
  return LABEL[id] ?? id;
}

/** What an engine runs and how (business-spec compute.engines). */
function engineText(id: string): string {
  const engine = contract.engines.find((e) => e.id === id);
  if (!engine) return "";
  const kinds = engine.kinds.map((k) => KIND[k] ?? k).join(" and ");
  const runs = engine.runs.length > 1 ? "managed or attached" : engine.runs[0];
  const policies = engine.enforcesPolicies ? "" : " Reads policy-protected tables through marts only.";
  return `Runs ${kinds}, ${runs}.${policies}`;
}

type Props = {
  value: AddOnEngine[];
  onChange: (value: AddOnEngine[]) => void;
  /** Add-ons the account has now: turning one of them off warns that its computes stop. */
  saved?: readonly AddOnEngine[];
  id?: string;
};

/**
 * Compute engines of an account (ADR-027): DuckDB is native and always on;
 * Spark and Trino are add-ons a platform admin enables per account.
 */
export function EnginesField({ value, onChange, saved = [], id = "engines" }: Props) {
  const toggle = (engine: AddOnEngine) =>
    onChange(value.includes(engine) ? value.filter((e) => e !== engine) : ADD_ON_ENGINES.filter((e) => e === engine || value.includes(e)));
  const stopping = saved.filter((engine) => !value.includes(engine));
  return (
    <fieldset className="flex flex-col gap-1.5" aria-describedby={stopping.length > 0 ? `${id}-warning` : undefined}>
      <legend className="pb-1 text-xs font-medium text-foreground">Engines</legend>
      <div className="flex items-start gap-2 rounded-md border border-border bg-subtle px-2.5 py-2">
        <Lock aria-hidden className="mt-0.5 size-4 shrink-0 text-muted" />
        <span className="min-w-0">
          <span className="block text-[13px] font-medium text-ink">
            DuckDB <span className="font-normal text-muted">- native, always on</span>
          </span>
          <span className="block text-xs text-muted">{engineText("duckdb")}</span>
        </span>
      </div>
      {ADD_ON_ENGINES.map((engine) => {
        const checked = value.includes(engine);
        return (
          <label
            key={engine}
            className={cn("flex cursor-pointer items-start gap-2 rounded-md border px-2.5 py-2", checked ? "border-accent" : "border-border hover:bg-subtle")}
          >
            <input type="checkbox" className="sr-only" checked={checked} onChange={() => toggle(engine)} />
            <span aria-hidden className={cn("mt-0.5 flex size-4 shrink-0 items-center justify-center rounded border", checked ? "border-accent bg-accent" : "border-border bg-surface")}>
              {checked ? <Check className="size-3 text-surface" /> : null}
            </span>
            <span className="min-w-0">
              <span className="block text-[13px] font-medium text-ink">
                {LABEL[engine]} <span className="font-normal text-muted">- add-on</span>
              </span>
              <span className="block text-xs text-muted">{engineText(engine)}</span>
            </span>
          </label>
        );
      })}
      {stopping.length > 0 ? (
        <p id={`${id}-warning`} role="status" className="flex items-start gap-1.5 text-xs text-foreground">
          <AlertTriangle aria-hidden className="mt-0.5 size-3.5 shrink-0 text-ink" />
          <span>
            Warning: turning off {stopping.map(engineLabel).join(" and ")} stops every {stopping.map(engineLabel).join(" and ")} compute in this account.
            Their definitions stay; they start again only if the add-on is turned back on.
          </span>
        </p>
      ) : (
        <p className="text-xs text-muted">Every engine reaches data only through the catalog, with short-lived credentials.</p>
      )}
    </fieldset>
  );
}

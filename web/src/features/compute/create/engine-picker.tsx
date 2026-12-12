"use client";

import { Lock } from "lucide-react";
import { cn } from "@/components/kit";
import type { EngineInfo, EngineName } from "@/lib/api/endpoints/compute";
import { ENGINE_LABEL, ENGINE_NAMES, KIND_LABEL, KNOWN_ENGINES } from "../model";

export const LOCKED_NOTE = "Add-on, not enabled for this account - ask your platform admin.";

type Props = { engines: EngineInfo[]; value: EngineName; onChange: (engine: EngineInfo) => void };

/**
 * One choice per engine of business-spec compute.engines. Engines the
 * account may not use (listEngines leaves them out) are shown locked, with
 * no way to buy them here.
 */
export function EnginePicker({ engines, value, onChange }: Props) {
  return (
    <fieldset className="flex flex-col gap-1">
      <legend className="mb-1 text-xs font-medium text-foreground">Engine</legend>
      <div role="radiogroup" aria-label="Engine" className="grid gap-2 sm:grid-cols-3">
        {ENGINE_NAMES.map((name) => {
          const info = engines.find((e) => e.name === name);
          const shown = info ?? KNOWN_ENGINES[name];
          const locked = !info;
          const selected = value === name;
          return (
            <button
              key={name}
              type="button"
              role="radio"
              aria-checked={selected}
              aria-disabled={locked || undefined}
              aria-label={ENGINE_LABEL[name]}
              aria-describedby={`engine-${name}-note`}
              onClick={() => (info ? onChange(info) : undefined)}
              className={cn(
                "flex flex-col items-start gap-0.5 rounded-md border px-2.5 py-2 text-left",
                selected ? "border-accent bg-subtle" : "border-border bg-surface",
                locked ? "cursor-not-allowed opacity-60" : "hover:bg-subtle",
              )}
            >
              <span className="flex items-center gap-1 text-[13px] font-medium text-ink">
                {locked ? <Lock aria-hidden className="size-3.5" /> : null}
                {ENGINE_LABEL[name]}
              </span>
              <span id={`engine-${name}-note`} className="text-[11px] text-muted">
                {locked
                  ? LOCKED_NOTE
                  : `${shown.tier === "native" ? "Native" : "Add-on"}; ${shown.kinds.map((k) => KIND_LABEL[k].toLowerCase()).join(", ")}`}
              </span>
            </button>
          );
        })}
      </div>
    </fieldset>
  );
}

"use client";

import type { SecurableType } from "@/lib/api/types";
import { coveredByAll, privilegesFor } from "./privileges";

type Props = {
  type: SecurableType;
  selected: string[];
  onChange: (next: string[]) => void;
  error?: string | null;
  /** Offer only these privileges (e.g. the system catalog's grantable list). */
  only?: readonly string[];
};

/**
 * Privileges valid for the securable type. Checking ALL PRIVILEGES subsumes
 * the privileges it covers; MANAGE and the EXTERNAL USE privileges stay
 * separate because ALL PRIVILEGES never includes them.
 */
export function PrivilegeChecklist({ type, selected, onChange, error, only }: Props) {
  const rules = privilegesFor(type).filter((rule) => !only || only.includes(rule.name));
  const all = selected.includes("ALL PRIVILEGES");
  const covered = coveredByAll(type);

  const toggle = (name: string, checked: boolean) => {
    if (name === "ALL PRIVILEGES" && checked) {
      onChange([...selected.filter((p) => !covered.has(p)), name]);
    } else {
      onChange(checked ? [...selected, name] : selected.filter((p) => p !== name));
    }
  };

  return (
    <fieldset aria-describedby={error ? "privileges-error" : undefined}>
      <legend className="mb-1 text-xs font-medium text-foreground">Privileges</legend>
      <ul className="grid grid-cols-1 gap-x-4 gap-y-1 sm:grid-cols-2">
        {rules.map((rule) => {
          const subsumed = all && covered.has(rule.name);
          return (
            <li key={rule.name}>
              <label className="flex items-start gap-2 py-0.5 text-[13px]" title={rule.note ?? undefined}>
                <input
                  type="checkbox"
                  className="mt-0.5 accent-accent"
                  checked={selected.includes(rule.name) || subsumed}
                  disabled={subsumed}
                  onChange={(event) => toggle(rule.name, event.target.checked)}
                />
                <span className={subsumed ? "text-muted" : "text-foreground"}>{rule.name}</span>
              </label>
            </li>
          );
        })}
      </ul>
      {error ? (
        <p id="privileges-error" role="alert" className="mt-1 text-xs text-destructive">
          {error}
        </p>
      ) : null}
    </fieldset>
  );
}

"use client";

import { Chip, cn } from "@/components/kit";
import { personaKey, type DevPersona } from "@/lib/session/dev-personas";

type Group = { label: string; personas: DevPersona[] };

/** Personas grouped by where they sign in: the account (or tenant) level, then each workspace. */
function groupsOf(personas: DevPersona[]): Group[] {
  const groups: Group[] = [];
  for (const p of personas) {
    const label = p.zone === "platform" ? "Platform console" : p.workspace ? `Workspace ${p.workspace}` : "Account console";
    const group = groups.find((g) => g.label === label);
    if (group) group.personas.push(p);
    else groups.push({ label, personas: [p] });
  }
  return groups;
}

/**
 * The "Dev users" list of the sign-in pages (dev-personas.json, seeded by
 * dev/seed-personas.sh): choosing one fills the sign-in fields; signing in
 * stays a separate click.
 */
export function DevUsers({
  personas,
  selected,
  onSelect,
}: {
  personas: DevPersona[];
  selected: string | null;
  onSelect: (persona: DevPersona) => void;
}) {
  if (personas.length === 0) return null;
  return (
    <section aria-labelledby="dev-users-heading" className="mt-5 border-t border-border pt-4">
      <h2 id="dev-users-heading" className="text-xs font-medium text-foreground">
        Dev users
      </h2>
      <p className="mt-0.5 text-xs text-muted">Seeded by dev/seed-personas.sh. Choose one to fill the form.</p>
      <div className="mt-2 flex flex-col gap-3">
        {groupsOf(personas).map((group) => (
          <div key={group.label} role="group" aria-label={group.label}>
            <p className="mb-1 text-[11px] font-medium text-muted uppercase">{group.label}</p>
            <ul className="flex flex-col gap-1">
              {group.personas.map((p) => {
                const key = personaKey(p);
                const active = key === selected;
                return (
                  <li key={key}>
                    <button
                      type="button"
                      aria-pressed={active}
                      onClick={() => onSelect(p)}
                      className={cn(
                        "flex w-full flex-col gap-0.5 rounded-md border px-2.5 py-1.5 text-left transition-colors",
                        "focus-visible:outline-2 focus-visible:outline-offset-1",
                        active ? "border-accent" : "border-border hover:bg-subtle",
                      )}
                    >
                      <span className="flex flex-wrap items-center gap-1.5">
                        <span className="font-mono text-xs font-medium text-ink">{p.principal}</span>
                        {p.account ? (
                          <Chip tone="outline" mono>
                            @{p.account}
                          </Chip>
                        ) : null}
                        <span className="text-xs text-muted">{p.role}</span>
                      </span>
                      <span className="text-[11px] text-muted">{p.can}</span>
                      {p.note ? <span className="text-[11px] text-foreground">{p.note}</span> : null}
                    </button>
                  </li>
                );
              })}
            </ul>
          </div>
        ))}
      </div>
    </section>
  );
}

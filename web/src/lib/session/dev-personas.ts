// Development personas of the sign-in pickers. dev-personas.json is the one
// list: dev/seed-personas.sh creates what each persona needs on the local
// stack (through the public API), and the sign-in pages offer the ones a
// person can sign in as. Names only - no secret is ever in the file.
import data from "./dev-personas.json";
import { isValidAccountName, isValidName } from "./dev-token";

export type PersonaZone = "platform" | "account" | "workspace";

export type DevPersona = {
  zone: PersonaZone;
  principal: string;
  /** null: the dev bootstrap account. */
  account: string | null;
  /** Workspace the persona works in (workspace zone). */
  workspace?: string;
  role: string;
  /** What the persona can do, one line. */
  can: string;
  /** Setup the persona needs beyond the seed script, e.g. a .env setting. */
  note?: string;
};

type RawPersona = DevPersona & { signIn?: boolean };

/** Personas a person can sign in as (service principals use OAuth and are left out), in file order. */
export const DEV_PERSONAS: readonly DevPersona[] = (data.personas as RawPersona[])
  .filter((p) => p.signIn !== false)
  .filter((p) => isValidName(p.principal) && (p.account === null || isValidAccountName(p.account)))
  .map(({ zone, principal, account, workspace, role, can, note }) => ({ zone, principal, account, workspace, role, can, note }));

export function personasFor(zones: readonly PersonaZone[]): DevPersona[] {
  return DEV_PERSONAS.filter((p) => zones.includes(p.zone));
}

/** Stable key of a persona (the same principal may exist in two accounts). */
export function personaKey(p: DevPersona): string {
  return `${p.account ?? ""}/${p.principal}`;
}

/**
 * Post-sign-in target for a persona: its workspace when the page was opened
 * without a target of its own, else `next` unchanged.
 */
export function personaTarget(p: DevPersona, next: string): string {
  if (p.workspace && next === "/") return `/w/${encodeURIComponent(p.workspace)}`;
  return next;
}

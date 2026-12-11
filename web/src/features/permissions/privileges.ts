import { contract } from "@/generated/contract";
import type { EffectivePermissions, SecurableType } from "@/lib/api/types";

// Privilege rules come from business-spec privileges (generated contract).
export type PrivilegeRule = (typeof contract.privileges)[number];

/** The API accepts underscores as a Databricks alias; show the canonical spaced form. */
export function canonicalPrivilege(name: string): string {
  return name.replaceAll("_", " ").toUpperCase();
}

/** Privileges grantable on a securable type (privileges.applies_to). */
export function privilegesFor(type: SecurableType): PrivilegeRule[] {
  return contract.privileges.filter((p) => (p.appliesTo as readonly string[]).includes(type));
}

/** Privileges an ALL PRIVILEGES grant covers on this type (everything but its excludes). */
export function coveredByAll(type: SecurableType): Set<string> {
  const all = contract.privileges.find((p) => p.name === "ALL PRIVILEGES");
  const excluded = new Set<string>(all?.excludes ?? []);
  return new Set(privilegesFor(type).map((p) => p.name).filter((name) => name !== "ALL PRIVILEGES" && !excluded.has(name)));
}

/** Whether an effective-permissions answer lists `privilege`. */
export function holdsPrivilege(effective: EffectivePermissions | undefined, privilege: string): boolean {
  return effective?.privileges.some((p) => canonicalPrivilege(p.privilege) === privilege) ?? false;
}

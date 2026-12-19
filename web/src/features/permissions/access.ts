import { contract } from "@/generated/contract";
import type { AccessStanding } from "@/components/patterns/access-cues";
import type { EffectivePermissions, SecurableType } from "@/lib/api/types";
import { canonicalPrivilege, coveredByAll } from "./privileges";

// What the caller may do on one securable, derived from its effective
// permissions (getEffectivePermissions of the caller) and, for lists, the
// object's browse_only flag - architecture.yaml#web_app.access_cues. The API
// stays the authority: cues only mirror it, the server checks every call.
//
// The answer of getEffectivePermissions already applies ALL PRIVILEGES
// expansion, the USE CATALOG / USE SCHEMA requirements and catalog bindings;
// the derivation below repeats the rules it can check locally so a looser
// answer (or a cached grant list) never shows more than the spec allows.

/**
 * Securable types getEffectivePermissions serves (openapi
 * getEffectivePermissions). A model version has no grants of its own: ask
 * about its registered model.
 */
export const EFFECTIVE_TYPES: readonly SecurableType[] = ["metastore", "catalog", "schema", "table", "volume", "function", "registered_model"];

/** Whether a cue can be derived for this type (else `known` stays false). */
export function servesEffective(type: SecurableType): boolean {
  return EFFECTIVE_TYPES.includes(type);
}

/** Lock tooltip of a browse-only object in lists and the tree. */
export { BROWSE_ONLY_HINT } from "@/components/patterns/access-cues";

/** Privileges with a named flag in `can` (business-spec privileges). */
export const CAN_PRIVILEGES = {
  browse: "BROWSE",
  readMetadata: "READ METADATA",
  useCatalog: "USE CATALOG",
  useSchema: "USE SCHEMA",
  select: "SELECT",
  modify: "MODIFY",
  manage: "MANAGE",
  execute: "EXECUTE",
  readVolume: "READ VOLUME",
  writeVolume: "WRITE VOLUME",
  createCatalog: "CREATE CATALOG",
  createSchema: "CREATE SCHEMA",
  createTable: "CREATE TABLE",
  createVolume: "CREATE VOLUME",
  createFunction: "CREATE FUNCTION",
  createModel: "CREATE MODEL",
  createModelVersion: "CREATE MODEL VERSION",
  applyTag: "APPLY TAG",
} as const;

export type CanKey = keyof typeof CAN_PRIVILEGES;
export type Can = Record<CanKey, boolean>;

/**
 * The caller's standing on the object, for the "Your access" cue:
 * full      - holds data or usage privileges (chips list them);
 * no-data   - may manage it (MANAGE or ownership) but not read its data;
 * browse    - sees metadata only (BROWSE / READ METADATA, or browse_only);
 * unknown   - not derived (loading, failed, or a type the API does not serve).
 */
export type Standing = AccessStanding;

export type AccessFacts = {
  type: SecurableType;
  fullName: string;
  /** Effective privileges, canonical names, after expansion and requirement checks. */
  privileges: ReadonlySet<string>;
  /** The caller owns the object (an OWNERSHIP source on the object itself). */
  owner: boolean;
  /** Effective permissions were derived (false while loading, on error, for unserved types). */
  known: boolean;
  /** Seen through BROWSE only: the object's browse_only flag, or no data/usage privilege at all. */
  browseOnly: boolean;
  standing: Standing;
  can: Can;
};

/** Data and usage privileges: holding one of them on the type means more than browsing. */
const DATA_PRIVILEGES: Partial<Record<SecurableType, readonly string[]>> = {
  catalog: ["USE CATALOG"],
  schema: ["USE SCHEMA"],
  table: ["SELECT", "MODIFY"],
  volume: ["READ VOLUME", "WRITE VOLUME"],
  function: ["EXECUTE"],
  registered_model: ["EXECUTE"],
};

function rule(privilege: string) {
  return contract.privileges.find((p) => p.name === privilege);
}

function appliesTo(privilege: string, type: SecurableType): boolean {
  return ((rule(privilege)?.appliesTo ?? []) as readonly string[]).includes(type);
}

/**
 * Effective privileges on `type` from a raw list: canonical names, ALL
 * PRIVILEGES expanded to what it covers on the type (never MANAGE, READ
 * METADATA or the EXTERNAL USE privileges), MANAGE added for the owner
 * (ownership_rules), and a privilege dropped when a usage privilege it
 * requires applies to this type but is missing (SELECT on a catalog needs
 * USE CATALOG and USE SCHEMA on it too). Requirements on ancestors a type
 * cannot hold (USE CATALOG for a schema) are the server's to check.
 */
export function effectivePrivileges(type: SecurableType, raw: readonly string[], owner = false): Set<string> {
  const held = new Set<string>();
  for (const name of raw.map(canonicalPrivilege)) {
    if (name === "ALL PRIVILEGES") coveredByAll(type).forEach((p) => held.add(p));
    else held.add(name);
  }
  if (owner) held.add("MANAGE");
  // Requirements chain (MODIFY needs SELECT needs USE SCHEMA...): repeat until stable.
  let changed = true;
  while (changed) {
    changed = false;
    for (const name of [...held]) {
      const missing = ((rule(name)?.requires ?? []) as readonly string[]).some((req) => appliesTo(req, type) && !held.has(req));
      if (missing) {
        held.delete(name);
        changed = true;
      }
    }
  }
  return held;
}

function canFrom(held: ReadonlySet<string>): Can {
  const can = {} as Can;
  for (const [key, privilege] of Object.entries(CAN_PRIVILEGES) as [CanKey, string][]) can[key] = held.has(privilege);
  return can;
}

type DeriveInput = {
  type: SecurableType;
  fullName: string;
  /** The caller's getEffectivePermissions answer, when loaded. */
  effective?: EffectivePermissions;
  /** The object's browse_only flag (lists, getTable...). */
  browseOnly?: boolean;
};

/** Derives the caller's access facts; pure, unit-tested. */
export function deriveAccess({ type, fullName, effective, browseOnly = false }: DeriveInput): AccessFacts {
  const known = effective !== undefined;
  const owner = effective?.privileges.some((p) => p.sources.some((s) => s.kind === "OWNERSHIP" && s.full_name === fullName && s.securable_type === type)) ?? false;
  const privileges = effectivePrivileges(type, effective?.privileges.map((p) => p.privilege) ?? [], owner);
  const data = (DATA_PRIVILEGES[type] ?? []).some((p) => privileges.has(p));
  const manages = privileges.has("MANAGE");
  // A metastore has no data; its standing is only manage or not.
  const standing: Standing = !known
    ? browseOnly
      ? "browse"
      : "unknown"
    : type === "metastore"
      ? manages || privileges.size > 0
        ? "full"
        : "browse"
      : data
        ? "full"
        : manages
          ? "no-data"
          : "browse";
  return { type, fullName, privileges, owner, known, browseOnly: browseOnly || standing === "browse", standing, can: canFrom(privileges) };
}

const NOUN: Partial<Record<SecurableType, string>> = { registered_model: "model", storage_credential: "storage credential", external_location: "external location", service_credential: "service credential" };

/** "table demo.sales.orders" */
export function securableLabel(type: SecurableType, fullName: string): string {
  return `${NOUN[type] ?? type} ${fullName}`;
}

/** Usage privileges a privilege needs on the object's ancestors (USE CATALOG / USE SCHEMA). */
function ancestorUsage(privilege: string, type: SecurableType): string[] {
  return ((rule(privilege)?.requires ?? []) as readonly string[]).filter((req) => req.startsWith("USE ") && !appliesTo(req, type));
}

/**
 * Why the caller cannot use `privilege` here, or null when it is held:
 * "Needs SELECT on table demo.sales.orders (and USE CATALOG, USE SCHEMA on its parents)."
 * MANAGE and ownership never give data access, so they get their own note.
 */
export function missingReason(facts: AccessFacts, privilege: string): string | null {
  const name = canonicalPrivilege(privilege);
  if (facts.privileges.has(name)) return null;
  if (!facts.known && !facts.browseOnly) return "Checking your access...";
  const target = securableLabel(facts.type, facts.fullName);
  // A usage privilege it needs on this very object, missing: name that one first.
  const local = ((rule(name)?.requires ?? []) as readonly string[]).filter((req) => appliesTo(req, facts.type) && !facts.privileges.has(req));
  const needs = [...local, name].join(" and ");
  const ancestors = ancestorUsage(name, facts.type);
  const parents = ancestors.length > 0 ? ` (with ${ancestors.join(" and ")} on its parents)` : "";
  const managerNote = facts.standing === "no-data" && DATA_PRIVILEGES[facts.type]?.includes(name) ? " MANAGE and ownership give no data access." : "";
  return `Needs ${needs} on ${target}${parents}.${managerNote}`;
}

/** Who to ask: "ask its owner admin or a catalog admin". */
export function askLine(owner: string | undefined, type: SecurableType = "table"): string {
  const admin = type === "metastore" || type === "catalog" ? "a metastore admin" : "a catalog admin";
  return owner ? `Ask its owner ${owner} or ${admin}.` : `Ask its owner or ${admin}.`;
}

/** Privileges the "Your access" cue lists per type, when held (business-spec privileges). */
const CUE_PRIVILEGES: Partial<Record<SecurableType, readonly string[]>> = {
  catalog: ["USE CATALOG", "USE SCHEMA", "SELECT", "MODIFY", "CREATE SCHEMA", "CREATE TABLE", "MANAGE"],
  schema: ["USE SCHEMA", "SELECT", "MODIFY", "CREATE TABLE", "CREATE VOLUME", "CREATE FUNCTION", "CREATE MODEL", "MANAGE"],
  table: ["SELECT", "MODIFY", "MANAGE"],
  volume: ["READ VOLUME", "WRITE VOLUME", "MANAGE"],
  function: ["EXECUTE", "MANAGE"],
  registered_model: ["EXECUTE", "CREATE MODEL VERSION", "MANAGE"],
  metastore: ["CREATE CATALOG", "MANAGE"],
};

/** The held privileges a "Your access" cue shows, in matrix order. */
export function cuePrivileges(facts: Pick<AccessFacts, "type" | "privileges">): string[] {
  return (CUE_PRIVILEGES[facts.type] ?? []).filter((p) => facts.privileges.has(p));
}

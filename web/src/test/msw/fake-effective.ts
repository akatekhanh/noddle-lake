// MSW handlers for getEffectivePermissions and getSchema over the fake db.
// Effective privileges are derived the way the authorization model grants
// them (owner of the securable: everything; owner of a container: MANAGE;
// grants on the securable or an ancestor, ALL PRIVILEGES expanded), unless a
// test sets db.current.effective. Group grants are not derived.
import { http, HttpResponse } from "msw";
import { canonicalPrivilege, coveredByAll, privilegesFor } from "@/features/permissions/privileges";
import type { EffectivePrivilege, PrivilegeSource, SecurableType } from "@/lib/api/types";
import { db } from "./fake-db";
import { caller } from "./fake-metastore";
import { specTypeOf, ucOwner } from "./fake-uc-objects";

/** Phase-9 leaves inside a schema (grant path types). */
const SCHEMA_LEAVES = new Set(["volume", "function", "registered_model"]);
/** Phase-9 metastore-level securables: their grants do not inherit from the metastore. */
const METASTORE_LEAVES = new Set(["credential", "external_location", "connection"]);

const UC = "*/api/2.1/unity-catalog";

type Level = { type: SecurableType; name: string; owner?: string };

function ancestry(type: SecurableType, fullName: string): Level[] {
  const [catalog = "", schema] = fullName.split(".");
  const levels: Level[] = [];
  if (METASTORE_LEAVES.has(type)) return [{ type, name: fullName, owner: ucOwner(type, fullName) }];
  if (SCHEMA_LEAVES.has(type)) levels.push({ type, name: fullName, owner: ucOwner(type, fullName) });
  if (type === "table") {
    const t = db.current.tables.find((x) => `${x.catalog_name}.${x.schema_name}.${x.name}` === fullName);
    levels.push({ type: "table", name: fullName, owner: t?.owner ?? undefined });
  }
  if (type === "table" || type === "schema" || SCHEMA_LEAVES.has(type)) {
    const name = `${catalog}.${schema}`;
    levels.push({ type: "schema", name, owner: db.current.schemas.find((s) => s.full_name === name)?.owner ?? undefined });
  }
  if (type !== "metastore") levels.push({ type: "catalog", name: catalog, owner: db.current.catalogs.find((c) => c.name === catalog)?.owner ?? undefined });
  // A metastore's admin holds every metastore privilege (source METASTORE_ADMIN); not derived below it.
  else levels.push({ type: "metastore", name: fullName, owner: db.current.metastores.find((m) => m.metastore_id === fullName)?.owner ?? undefined });
  return levels;
}

export function deriveEffective(type: SecurableType, fullName: string, principal: string): EffectivePrivilege[] {
  const override = db.current.effective[`${type}:${fullName}:${principal}`];
  if (override) return override;
  const sources = new Map<string, PrivilegeSource[]>();
  const add = (privilege: string, source: PrivilegeSource) => sources.set(privilege, [...(sources.get(privilege) ?? []), source]);
  const spec = specTypeOf(type, fullName) as SecurableType;
  const applicable: string[] = privilegesFor(spec).map((p) => p.name).filter((name) => name !== "ALL PRIVILEGES");
  ancestry(type, fullName).forEach((level, index) => {
    const at = { securable_type: level.type, full_name: level.name };
    if (level.owner === principal) {
      if (index === 0) applicable.forEach((p) => add(p, { kind: level.type === "metastore" ? "METASTORE_ADMIN" : "OWNERSHIP", ...at }));
      else add("MANAGE", { kind: "OWNERSHIP", ...at });
    }
    const grant = db.current.grants[`${level.type}:${level.name}`]?.find((g) => g.principal === principal);
    for (const raw of grant?.privileges ?? []) {
      const granted = canonicalPrivilege(raw);
      const conferred = granted === "ALL PRIVILEGES" ? [...coveredByAll(spec)] : applicable.includes(granted) ? [granted] : [];
      conferred.forEach((p) => add(p, { kind: index === 0 ? "DIRECT" : "INHERITED", granted, ...at }));
    }
  });
  return applicable.filter((p) => sources.has(p)).map((privilege) => ({ privilege, sources: sources.get(privilege)! }));
}

function holdsManage(type: SecurableType, fullName: string): boolean {
  const held = deriveEffective(type, fullName, caller.principal);
  // No MANAGE on a metastore: its admin is the one who sees everyone's.
  return held.some((p) => p.privilege === "MANAGE" || p.sources.some((s) => s.kind === "METASTORE_ADMIN"));
}

export const fakeEffectiveHandlers = [
  http.get(`${UC}/effective-permissions/:type/:fullName`, ({ params, request }) => {
    const type = String(params.type) as SecurableType;
    const fullName = String(params.fullName);
    const principal = new URL(request.url).searchParams.get("principal") ?? caller.principal;
    if (principal !== caller.principal && !holdsManage(type, fullName)) {
      return HttpResponse.json({ error_code: "PERMISSION_DENIED", message: "PERMISSION_DENIED: you need MANAGE" }, { status: 403 });
    }
    return HttpResponse.json({ principal, securable_type: type, full_name: fullName, privileges: deriveEffective(type, fullName, principal) });
  }),
  http.get(`${UC}/schemas/:fullName`, ({ params }) => {
    const schema = db.current.schemas.find((s) => s.full_name === params.fullName);
    return schema
      ? HttpResponse.json(schema)
      : HttpResponse.json({ error_code: "NOT_FOUND", message: "NOT_FOUND: no such schema" }, { status: 404 });
  }),
];

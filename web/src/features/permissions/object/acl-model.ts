import type { ObjectAclEntry, ObjectAclUpdate, ObjectPermissions } from "@/lib/api/types";

// Pure helpers over an ObjectPermissions answer (business-spec
// permissions_api): split each principal's levels into direct and
// inherited ones, and build the PUT body that keeps every other direct entry.

export const OWNER_LEVEL = "IS_OWNER";

export type AclRow = {
  principal: string;
  principalType?: ObjectAclEntry["principal_type"];
  direct: string[];
  inherited: { level: string; from: string[] }[];
};

export function aclRows(acl: ObjectPermissions | undefined): AclRow[] | undefined {
  return acl?.access_control_list.map((entry) => ({
    principal: entry.principal,
    principalType: entry.principal_type,
    direct: entry.all_permissions.filter((p) => !p.inherited).map((p) => p.permission_level),
    inherited: entry.all_permissions
      .filter((p) => p.inherited)
      .map((p) => ({ level: p.permission_level, from: p.inherited_from_object ?? [] })),
  }));
}

/**
 * The PUT body after removing `level` from `principal`: every other direct
 * entry stays (PUT replaces all direct entries). IS_OWNER is never sent; the
 * owner changes only by transferring ownership.
 */
export function withoutDirect(acl: ObjectPermissions, principal: string, level: string): ObjectAclUpdate {
  const list: ObjectAclUpdate["access_control_list"] = [];
  for (const row of aclRows(acl) ?? []) {
    for (const held of row.direct) {
      if (held === OWNER_LEVEL) continue;
      if (row.principal === principal && held === level) continue;
      list.push({ principal: row.principal, permission_level: held });
    }
  }
  return { access_control_list: list };
}

/** "workspace admins" for an inherited_from entry like `workspace/<id>/admins`, else the raw source. */
export function describeSource(source: string): string {
  if (/(^|\/)admins$/.test(source)) return "workspace admins";
  const [type, id] = source.split("/");
  return id ? `${type?.replaceAll("-", " ")} ${id}` : source;
}

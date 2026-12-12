import { http, unwrap } from "../client";
import type { ObjectAclUpdate, ObjectPermissions, PermissionLevelInfo, PermissionObjectType } from "../types";

// The generic permissions API over workspace objects (business-spec
// permissions_api): GET lists direct and inherited entries, PUT replaces
// every direct entry, PATCH only adds, permission-levels lists the type's
// levels lowest first.

type Target = { objectType: PermissionObjectType; objectId: string };

function path({ objectType, objectId }: Target) {
  return { params: { path: { object_type: objectType, object_id: objectId } } };
}

export async function getObjectPermissions(target: Target): Promise<ObjectPermissions> {
  return unwrap(await http().GET("/1.0/lake/permissions/{object_type}/{object_id}", path(target)));
}

/** PUT: the list becomes the object's direct entries; inherited entries stay. */
export async function setObjectPermissions(target: Target, body: ObjectAclUpdate): Promise<ObjectPermissions> {
  return unwrap(await http().PUT("/1.0/lake/permissions/{object_type}/{object_id}", { ...path(target), body }));
}

/** PATCH: adds entries; never lowers or removes one. */
export async function updateObjectPermissions(target: Target, body: ObjectAclUpdate): Promise<ObjectPermissions> {
  return unwrap(await http().PATCH("/1.0/lake/permissions/{object_type}/{object_id}", { ...path(target), body }));
}

export async function getObjectPermissionLevels(target: Target): Promise<PermissionLevelInfo[]> {
  const data = unwrap(await http().GET("/1.0/lake/permissions/{object_type}/{object_id}/permission-levels", path(target)));
  return data.permission_levels ?? [];
}

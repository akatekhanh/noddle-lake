// The generic workspace-object permissions panel (business-spec
// permissions_api). Areas with their own ACL panels (compute, workflows,
// jobs, database instances) can migrate to it.
export { ObjectPermissionsPanel } from "./object-permissions-panel";
export { aclRows, withoutDirect, describeSource, type AclRow } from "./acl-model";
export { useObjectPermissions, useObjectPermissionLevels, useWriteObjectPermissions, objectPermissionKeys, type ObjectTarget } from "./queries";
